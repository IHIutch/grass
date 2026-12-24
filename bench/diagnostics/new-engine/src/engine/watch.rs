//! Compiles again after an edit. The first compile records what each
//! statement at the top level of a file reads, sets, says and prints. The next
//! one goes through the program in the same order. It runs a statement only if
//! that is new or if something it read is different now. For all others it
//! repeats what they set and said, and keeps what they printed.
//!
//! Anything that this does not cover is given up: then the compile starts from
//! nothing. So is every error, whose text a whole compile knows best.

use super::eval::*;
use super::messages::Say;
use crate::files::Syntax;
use crate::program::*;
use crate::sheet::{Chain, Map, Piece, Printed};
use crate::values::builtins::BUILTINS;
use crate::values::*;
use crate::vars::{Current, Given, Member as Kind, Note, Record};
use std::ops::Range;

/// A statement at the top level of a file, with those that the parser added.
struct Group {
    /// Where it is in the file.
    at: Range<u32>,
    stmts: Block,
    notices: Vec<Notice>,
    /// Whether it sets a variable with `!global`.
    globals: bool,
}

/// A file that was parsed in an environment, like `Parsed`.
struct Source {
    groups: Vec<Group>,
    /// Whether it is known where they are.
    exact: bool,
}

/// One time that a file ran.
struct FileRun {
    /// Its number in `Run::parsed`.
    parsed: usize,
    module: u32,
    current: Current,
    /// The module of the sheet and its root.
    sheet: (u32, u32),
    frames: Vec<Frame>,
    loading: Vec<(u32, Option<Span>)>,
    /// One for each group.
    steps: Vec<Step>,
    /// Whether the root had anything in the end.
    prints: bool,
}

enum Step {
    Unit(Unit),
    /// It loads files.
    Load {
        unit: Unit,
        runs: Vec<usize>,
        took: bool,
    },
}

#[derive(Default)]
struct Unit {
    /// Whether it did not run yet.
    fresh: bool,
    vague: bool,
    notes: Vec<Note>,
    /// Whether it cannot run again by itself.
    solid: bool,
    /// Variables with the values that they have after it, and their origins.
    writes: Vec<(u32, V, u32)>,
    defines: Vec<(Kind, u32, u32)>,
    taken: Vec<Given>,
    said: Vec<Say>,
    printed: Printed,
}

#[derive(Default)]
pub(super) struct Watch {
    sources: Vec<Source>,
    runs: Vec<FileRun>,
    /// The runs of the files that the running statement loaded.
    loaded: Vec<usize>,
    /// Whether a statement is running that loads nothing.
    inside: bool,
    /// The file for whose statements everything is set.
    entered: Option<usize>,
    /// How many statements there are, and how many ran.
    pub all: usize,
    pub ran: usize,
}

type Out = (String, Option<Map>);

fn loads(ast: &Ast, block: Block) -> bool {
    let stmts = &ast.stmts[block.start as usize..(block.start + block.len) as usize];
    stmts.iter().any(|s| matches!(s, Stmt::Use(_) | Stmt::Forward(_) | Stmt::Import(_)))
}

/// Splits what the parser found.
fn groups_of(whole: Whole) -> Vec<Group> {
    let Whole { block, notices, ends, .. } = whole;
    let (mut notices, mut groups) = (notices.into_iter(), Vec::with_capacity(ends.len() + 1));
    let mut last = End { start: 0, end: 0, stmts: 0, notices: 0, globals: 0 };
    for end in ends {
        groups.push(Group {
            at: end.start..end.end,
            stmts: Block { start: block.start + last.stmts, len: end.stmts - last.stmts },
            notices: notices.by_ref().take((end.notices - last.notices) as usize).collect(),
            globals: end.globals != last.globals,
        });
        last = end;
    }
    if last.stmts < block.len {
        // What `!global` sets.
        let stmts = Block { start: block.start + last.stmts, len: block.len - last.stmts };
        groups.push(Group { at: u32::MAX..u32::MAX, stmts, notices: notices.collect(), globals: true });
    }
    groups
}

/// What has to be parsed again.
struct Region {
    /// The groups that go, and what they and the space around them are.
    groups: Range<usize>,
    old: Range<u32>,
    new: Range<u32>,
    /// Where the next statement starts now.
    stop: usize,
}

fn region(groups: &[Group], old: &[u8], new: &[u8]) -> Region {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let rest = old.len().min(new.len()) - same;
    let tail = old.iter().rev().zip(new.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let changed_to = old.len() - tail;
    let moved = |at: usize| at + new.len() - old.len();
    let ends = |g: &Group| matches!(old[g.at.end as usize - 1], b';' | b'}' | b'/');
    let is_before = |g: &Group| (g.at.end as usize) < same || g.at.end as usize == same && ends(g);
    let mut from = groups.iter().take_while(|g| is_before(g)).count();
    // The line of the next statement is as it was, and so is the end of the one
    // before.
    let line = |at: usize| old[..at].iter().rposition(|&b| b == b'\n').map(|i| i + 1);
    let is_after = |g: &Group| {
        let at = g.at.start as usize;
        at == u32::MAX as usize || line(at).is_some_and(|line| line > changed_to)
    };
    let to = from + groups[from..].iter().take_while(|g| !is_after(g)).count();
    let next = groups.get(to).filter(|g| g.at.start != u32::MAX).map(|g| g.at.start as usize);
    let end = next.map_or(old.len(), |at| line(at).unwrap());
    if from > 0 && groups[from - 1].at.end as usize == end {
        // The end of a statement and what comes after it need two offsets.
        from -= 1;
    }
    let start = if from == 0 { 0 } else { groups[from - 1].at.end };
    Region {
        groups: from..to,
        old: start..end as u32,
        new: start..moved(end) as u32,
        stop: next.map_or(usize::MAX, moved),
    }
}

/// Whether it is a function with the name of a built-in one. Nobody notes the
/// look at such a name.
fn hides_builtin(ast: &Ast, g: &Group) -> bool {
    let own = BUILTINS.len() as u32 + FIRST_NAME;
    let stmts = &ast.stmts[g.stmts.start as usize..(g.stmts.start + g.stmts.len) as usize];
    stmts.iter().any(|s| matches!(*s, Stmt::DefineFunction(_, id) if ast.callables[id as usize].name < own))
}

/// The names that a statement gives something to.
fn names(ast: &Ast, groups: &[Group]) -> Vec<(u8, u32)> {
    let mut names = Vec::new();
    for g in groups {
        for s in &ast.stmts[g.stmts.start as usize..(g.stmts.start + g.stmts.len) as usize] {
            names.extend(match *s {
                Stmt::SetGlobal(slot, _) | Stmt::DefaultGlobal(slot, ..) => Some((0, slot)),
                Stmt::DefineFunction(slot, _) => Some((1, slot)),
                Stmt::DefineMixin(slot, _) => Some((2, slot)),
                _ => None,
            });
        }
    }
    names.sort_unstable();
    names
}

/// Why a compile starts from nothing.
pub type Lost = &'static str;

impl<'a> Engine<'a> {
    // ---- the first time -------------------------------------------------

    /// Records from now on.
    pub fn record(&mut self) {
        self.vars.recorder.on = true;
        self.watch = Some(Box::default());
        if self.hosted.any() {
            self.vars.recorder.lost = Some("functions or importers of the host");
        }
    }

    /// Whether the file that is about to run has to be recorded.
    pub(super) fn records(&self) -> bool {
        self.watch.as_ref().is_some_and(|w| !w.inside)
    }

    /// Notes a file that was just parsed.
    pub(super) fn note_source(&mut self, whole: Whole) {
        let exact = !whole.ends.is_empty() || whole.block.len == 0;
        let groups = if exact {
            groups_of(whole)
        } else {
            // The indented syntax. The first has all of the notices.
            let mut notices = whole.notices;
            let block = whole.block;
            let one = |i| Group {
                at: 0..0,
                stmts: Block { start: block.start + i, len: 1 },
                notices: std::mem::take(&mut notices),
                globals: false,
            };
            (0..block.len).map(one).collect()
        };
        let watch = self.watch.as_mut().unwrap();
        watch.sources.push(Source { groups, exact });
    }

    /// Runs a file that is `parsed` and at the top level.
    pub(super) fn record_file(&mut self, parsed: usize) -> R<()> {
        let outer = (self.vars.recorder.take(), std::mem::take(&mut self.said.said));
        let mut watch = self.watch.take().unwrap();
        let loaded = std::mem::take(&mut watch.loaded);
        let number = watch.runs.len();
        watch.runs.push(FileRun {
            parsed,
            module: self.vars.now,
            current: self.vars.current,
            sheet: self.sheet.here(),
            frames: self.run.frames.clone(),
            loading: self.run.loading.clone(),
            steps: Vec::new(),
            prints: false,
        });
        let count = watch.sources[parsed].groups.len();
        self.watch = Some(watch);
        self.say_all_notices(parsed);
        let mut steps = Vec::with_capacity(count);
        for i in 0..count {
            let watch = self.watch.as_mut().unwrap();
            let stmts = watch.sources[parsed].groups[i].stmts;
            let loading = loads(&self.ast, stmts);
            watch.inside = !loading;
            let had = !self.sheet.is_empty_root();
            self.start_unit();
            let before = self.sheet.before();
            self.exec(stmts)?;
            let unit = self.end_unit(before);
            let watch = self.watch.as_mut().unwrap();
            watch.inside = false;
            steps.push(if loading {
                let took = had && self.sheet.is_empty_root();
                Step::Load { unit, runs: std::mem::take(&mut watch.loaded), took }
            } else {
                Step::Unit(unit)
            });
        }
        let prints = !self.sheet.is_empty_root();
        let watch = self.watch.as_mut().unwrap();
        watch.all += count;
        (watch.runs[number].steps, watch.runs[number].prints) = (steps, prints);
        watch.loaded = loaded;
        watch.loaded.push(number);
        self.vars.recorder.give_back(outer.0);
        self.said.said = outer.1;
        Ok(())
    }

    fn say_all_notices(&mut self, parsed: usize) {
        if !self.v.tell {
            return;
        }
        let groups = std::mem::take(&mut self.watch.as_mut().unwrap().sources[parsed].groups);
        for group in &groups {
            self.say_notices(&group.notices);
        }
        self.watch.as_mut().unwrap().sources[parsed].groups = groups;
        self.said.said.clear();
    }

    fn start_unit(&mut self) {
        self.vars.recorder.start();
        self.said.start_unit(&mut self.ast);
    }

    fn end_unit(&mut self, before: crate::sheet::Before) -> Unit {
        let Record { notes, writes, defines, said: repeated, taken, vague, solid } = self.vars.recorder.take();
        let mut said = std::mem::take(&mut self.said.said);
        for number in repeated {
            if !said.iter().any(|s| s.number == number) {
                said.push(Say { number, kind: None, text: None, repeated: true });
            }
        }
        let vars = &self.vars;
        let writes = writes.iter().map(|&slot| (slot, vars.value(slot), vars.origin(slot))).collect();
        Unit {
            fresh: false,
            vague,
            solid,
            notes,
            writes,
            defines,
            taken,
            said,
            printed: self.sheet.printed_since(before),
        }
    }

    /// Why the next compile cannot use this one, if so.
    fn lost(&self) -> Option<Lost> {
        let looked = self.sheet.looked.then_some("a look at the selectors after every @extend so far");
        self.vars.recorder.lost.or(looked).or(self.sheet.entangled())
    }

    // ---- the next time --------------------------------------------------

    /// Compiles again after files got another text.
    pub fn again(&mut self, edits: &[(String, Vec<u8>)]) -> Result<Out, Lost> {
        if let Some(lost) = self.lost() {
            return Err(lost);
        }
        // What the last compile did at the end.
        self.sheet.reopen();
        self.vars.recorder.again = true;
        let (mut written, mut defined): (Vec<u32>, Vec<(Kind, u32)>) = Default::default();
        let watch = self.watch.as_ref().unwrap();
        for run in &watch.runs {
            for Step::Unit(unit) | Step::Load { unit, .. } in &run.steps {
                written.extend(unit.writes.iter().map(|w| w.0));
                defined.extend(unit.defines.iter().map(|d| (d.0, d.1)));
            }
        }
        for (path, bytes) in edits {
            self.edit(path, bytes)?;
        }
        for slot in written {
            self.vars.reset(slot);
        }
        for (member, slot) in defined {
            self.vars.restore_callable(member, slot, NONE);
        }
        self.said.start_again(&mut self.vars.recorder.heard);
        let mut watch = self.watch.take().unwrap();
        (watch.ran, watch.all, watch.entered) = (0, 0, None);
        let mut pieces = Vec::new();
        let mut chain = self.sheet.start_chain(watch.runs[0].sheet.1);
        self.go_through(&mut watch, 0, &mut chain, &mut pieces)?;
        self.sheet.end_chain(chain);
        self.watch = Some(watch);
        if let Some(lost) = self.lost() {
            return Err(lost);
        }
        if self.origins.missed {
            return Err("an origin that was not tracked");
        }
        self.sheet.set_pieces(pieces);
        self.sheet.finish(&mut self.v, &self.files.sources).map_err(|_| "an error")
    }

    /// Goes through one run of a file.
    fn go_through(
        &mut self,
        watch: &mut Watch,
        number: usize,
        chain: &mut Chain,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Lost> {
        let parsed = watch.runs[number].parsed;
        if self.v.tell && watch.sources[parsed].groups.iter().any(|g| !g.notices.is_empty()) {
            self.go_to(watch, number);
            for group in &watch.sources[parsed].groups {
                self.say_notices(&group.notices);
            }
            self.said.said.clear();
        }
        let mut steps = std::mem::take(&mut watch.runs[number].steps);
        let last_took = steps.iter().rposition(|s| matches!(s, Step::Load { took: true, .. }));
        watch.all += steps.len();
        for (i, step) in steps.iter_mut().enumerate() {
            match step {
                Step::Unit(unit) => {
                    if unit.fresh || self.is_stale(unit) {
                        watch.ran += 1;
                        if unit.solid {
                            return Err("a statement that loads a module");
                        }
                        if self.sheet.copied.contains(&watch.runs[number].sheet.0) {
                            return Err("a module that a mixin prints again");
                        }
                        let loose = unit.printed.loose;
                        let stmts = watch.sources[parsed].groups[i].stmts;
                        self.run_again(watch, number, stmts, unit)?;
                        if (loose || unit.printed.loose) && last_took.is_some_and(|last| i < last) {
                            return Err("a comment before a @use");
                        }
                    } else {
                        self.repeat(unit);
                    }
                    self.sheet.link(chain, &unit.printed);
                    pieces.push(unit.printed.piece.clone());
                }
                Step::Load { unit, runs, took } => {
                    if unit.fresh || self.is_stale(unit) {
                        return Err("a @use or @forward with values that changed");
                    }
                    self.repeat(unit);
                    if *took {
                        *chain = self.sheet.start_chain(watch.runs[number].sheet.1);
                    }
                    for &run in runs.iter() {
                        let root = watch.runs[run].sheet.1;
                        if root == watch.runs[number].sheet.1 {
                            self.go_through(watch, run, chain, pieces)?;
                            continue;
                        }
                        let mut own = self.sheet.start_chain(root);
                        self.go_through(watch, run, &mut own, pieces)?;
                        if self.sheet.end_chain(own) != watch.runs[run].prints {
                            return Err("a module that prints something for the first time or no more");
                        }
                    }
                }
            }
        }
        watch.runs[number].steps = steps;
        Ok(())
    }

    /// Whether a statement might do something else now.
    fn is_stale(&self, unit: &Unit) -> bool {
        unit.vague || unit.notes.iter().any(|n| !self.vars.holds(n)) || !self.said.can_repeat(&self.vars, &unit.said)
    }

    /// Does what the statement did, except for what it printed.
    fn repeat(&mut self, unit: &Unit) {
        for &(slot, value, origin) in &unit.writes {
            self.vars.restore(slot, value, origin);
        }
        for &(member, slot, id) in &unit.defines {
            self.vars.restore_callable(member, slot, id);
        }
        self.said.repeat(&mut self.vars.recorder.heard, &unit.said);
    }

    /// Goes to the place in the program from which a file was run.
    fn go_to(&mut self, watch: &mut Watch, number: usize) {
        if watch.entered.replace(number) != Some(number) {
            let run = &watch.runs[number];
            self.run.frames.clone_from(&run.frames);
            self.run.loading.clone_from(&run.loading);
            self.switch_file(self.run.parsed[run.parsed].path);
        }
    }

    fn run_again(&mut self, watch: &mut Watch, number: usize, stmts: Block, unit: &mut Unit) -> Result<(), Lost> {
        self.go_to(watch, number);
        let run = &watch.runs[number];
        let parsed = self.run.parsed[run.parsed];
        (self.vars.now, self.vars.current) = (run.module, run.current);
        self.vars.set_config(std::mem::take(&mut unit.taken));
        self.run.stack.clear();
        self.run.stack.resize(parsed.slots as usize, V::Undef);
        (self.run.base, self.run.outer, self.run.content) = (0, NONE, NONE);
        self.run.contents.clear();
        self.sheet.run_again_in(run.sheet.0);
        self.start_unit();
        let before = self.sheet.before();
        self.exec(stmts).map_err(|_| "an error")?;
        let old = std::mem::replace(unit, self.end_unit(before));
        for write in &mut unit.writes {
            // The same content is the same value for whoever reads it.
            let same = |w: &&(u32, V, u32)| w.0 == write.0 && w.1 != write.1 && self.v.identical(w.1, write.1);
            if let Some(before) = old.writes.iter().find(same) {
                write.1 = before.1;
                self.vars.restore(write.0, write.1, write.2);
            }
        }
        Ok(())
    }

    // ---- edits ----------------------------------------------------------

    /// Gives a file another text, and parses the statements again that changed.
    fn edit(&mut self, path: &str, bytes: &[u8]) -> Result<(), Lost> {
        if !self.files.has(path) {
            return Err("a new file");
        }
        let Ok(text) = std::str::from_utf8(bytes) else { return Err("an error") };
        let path = self.v.intern(path);
        let old = self.files.bytes(&self.v, path);
        if old == bytes {
            return Ok(());
        }
        let text = self.v.intern(text);
        let text = self.v.text(text);
        self.files.edit(path, text);
        let copies = self.files.sources.copies(path);
        let parsed: Vec<usize> = (0..self.run.parsed.len()).filter(|&i| self.run.parsed[i].path == path).collect();
        if copies.len() != parsed.len() || self.files.syntax(&self.v, path) == Syntax::Sass {
            return Err("a file that a block imports, or one in the indented syntax");
        }
        if old.starts_with(b"\xef\xbb\xbf") || bytes.starts_with(b"\xef\xbb\xbf") {
            return Err("a byte order mark");
        }
        self.said.forget(&self.style.path(self.v.text(path)), path, &mut self.watch);
        for (copy, parsed) in copies.into_iter().zip(parsed) {
            self.edit_copy(copy, parsed, old, text)?;
        }
        Ok(())
    }

    fn edit_copy(&mut self, copy: u32, number: usize, old: &[u8], text: &'a str) -> Result<(), Lost> {
        let mut watch = self.watch.take().unwrap();
        let source = &mut watch.sources[number];
        if !watch.runs.iter().any(|r| r.parsed == number) {
            return Err("a file that a mixin loads");
        }
        if !source.exact {
            return Err("a file whose statements have no place");
        }
        let Region { groups, old: before, new, stop } = region(&source.groups, old, text.as_bytes());
        let base = self.files.sources.replace(copy, text, before.clone(), new.clone());
        let Parsed { path, env, slots, .. } = self.run.parsed[number];
        let file = crate::files::File { path, text, base, syntax: self.files.syntax(&self.v, path) };
        let calculation = self.ast.own_calculation;
        let imported = self.run.parsed[number].imported;
        let parser = Parser::new(&mut self.v, &mut self.ast, &mut self.vars, &mut self.files, file, env, imported);
        let whole = parser.region(new.start as usize, stop, slots).map_err(|_| "an error")?;
        self.run.parsed[number].slots = whole.slots;
        let fresh = groups_of(whole);
        let gone = &source.groups[groups.clone()];
        if self.ast.own_calculation != calculation {
            return Err("a function with the name of a calculation");
        }
        if fresh.iter().chain(gone).any(|g| g.globals || loads(&self.ast, g.stmts)) {
            return Err("an edit of @use, @forward, @import or !global");
        }
        if fresh.iter().chain(gone).any(|g| hides_builtin(&self.ast, g)) {
            return Err("an edit of a function with the name of a built-in one");
        }
        if fresh.last().is_some_and(|g| g.at.end > new.end) {
            return Err("a statement without an end");
        }
        if !self.vars.is_simple() && names(&self.ast, gone) != names(&self.ast, &fresh) {
            return Err("other names in a project with modules");
        }
        for run in watch.runs.iter_mut().filter(|r| r.parsed == number) {
            let mut taken = Vec::new();
            for step in &mut run.steps[groups.clone()] {
                if let Step::Unit(unit) = step {
                    taken.append(&mut unit.taken);
                }
            }
            let unit = || Step::Unit(Unit { fresh: true, taken: taken.clone(), ..Unit::default() });
            let new: Vec<Step> = fresh.iter().map(|_| unit()).collect();
            run.steps.splice(groups.clone(), new);
        }
        for g in source.groups[groups.end..].iter_mut().filter(|g| g.at.start != u32::MAX) {
            let moved = |at: u32| at - before.end + new.end;
            g.at = moved(g.at.start)..moved(g.at.end);
        }
        source.groups.splice(groups, fresh);
        self.watch = Some(watch);
        Ok(())
    }

    /// How many statements there are, and how many of these ran.
    pub fn counts(&self) -> (usize, usize) {
        self.watch.as_ref().map_or((0, 0), |w| (w.all, w.ran))
    }
}

impl Watch {
    /// Everything that statements said.
    pub(super) fn said(&mut self) -> impl Iterator<Item = &mut Say> {
        let steps = self.runs.iter_mut().flat_map(|r| &mut r.steps);
        steps.flat_map(|s| match s {
            Step::Unit(unit) | Step::Load { unit, .. } => &mut unit.said,
        })
    }
}

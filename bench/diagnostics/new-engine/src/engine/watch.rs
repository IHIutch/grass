//! Compiles again after an edit. A compile records what each statement at the
//! top level of a file reads, sets, says and prints. The next one goes through
//! the program from the start and loads every file again, but parses only what
//! changed. It runs a statement only if that is new or if something it read is
//! different now. For all others it repeats what they set and said, and keeps
//! what they printed.
//!
//! An error may stop it anywhere. The next compile knows no less because of
//! that. The few things that this does not cover are given up: then the compile
//! starts from nothing.

use super::eval::*;
use super::messages::Say;
use crate::files::{File, Inlined};
use crate::host::Syntax;
use crate::program::*;
use crate::sheet::{Map, Printed};
use crate::url;
use crate::values::*;
use crate::vars::{Keeper, Namespaces, Record};
use std::ops::Range;
use std::sync::Arc;

/// What the statements of a `Group` load.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Loads {
    Nothing,
    Import,
    /// `@use` or `@forward`.
    Module,
}

/// A statement at the top level of a file, with those that the parser added.
struct Group<'a> {
    /// Where it is in the file.
    at: Range<u32>,
    stmts: Block,
    notices: Vec<Notice>,
    /// The files that its blocks import.
    inlined: Vec<Inlined<'a>>,
    /// Whether it sets a variable with `!global`.
    globals: bool,
    loads: Loads,
}

/// A file that was parsed in an environment, like `Parsed`.
struct Source<'a> {
    /// Its text then, and its number in `Files::sources`.
    text: &'a str,
    copy: u32,
    syntax: Syntax,
    groups: Vec<Group<'a>>,
    /// The namespaces in sight before its own, and all of them.
    outside: Namespaces,
    inside: Namespaces,
    /// See `Whole::spaces`.
    spaces: Option<bool>,
    /// Whether it is as it has to be in this compile.
    is_new: bool,
    /// How often it ran in this compile, and what it did each time.
    times: usize,
    runs: Vec<FileRun>,
}

#[derive(Default)]
struct FileRun {
    /// What loaded it.
    frames: Vec<Span>,
    /// One for each group.
    units: Vec<Unit>,
}

struct Unit {
    /// Whether it did not run yet.
    fresh: bool,
    record: Record,
    said: Vec<Say>,
    printed: Printed,
    /// See `Run::loaded`.
    loaded: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Watch<'a> {
    sources: Vec<Source<'a>>,
    /// Whether a statement is running that loads nothing.
    pub inside: bool,
    /// How many statements there are, and how many ran.
    pub all: usize,
    pub ran: usize,
    /// What `Run::loaded` was last, and the URLs of that.
    pub loaded: (Vec<u32>, Arc<[String]>),
}

impl Default for Unit {
    fn default() -> Self {
        let (record, printed) = (Record::default(), Printed::default());
        Unit { fresh: true, record, said: Vec::new(), printed, loaded: Vec::new() }
    }
}

/// Splits what the parser found.
fn groups_of<'a>(ast: &Ast, whole: &mut Whole<'a>) -> Vec<Group<'a>> {
    let mut notices = std::mem::take(&mut whole.notices).into_iter();
    let mut inlined = std::mem::take(&mut whole.inlined).into_iter();
    let mut groups = Vec::with_capacity(whole.ends.len() + 1);
    let mut last = End { start: 0, end: 0, stmts: 0, notices: 0, globals: 0, inlined: 0 };
    // What `!global` sets has no place.
    let rest = End { start: NONE, end: NONE, stmts: whole.block.len, notices: NONE, globals: NONE, inlined: NONE };
    for end in whole.ends.drain(..).chain([rest]) {
        let stmts = Block { start: whole.block.start + last.stmts, len: end.stmts - last.stmts };
        if end.start == NONE && stmts.len == 0 {
            break;
        }
        let loads = ast.stmts[stmts.start as usize..(stmts.start + stmts.len) as usize].iter().find_map(|s| match s {
            Stmt::Use(_) | Stmt::Forward(_) => Some(Loads::Module),
            Stmt::Import(_) => Some(Loads::Import),
            _ => None,
        });
        groups.push(Group {
            at: end.start..end.end,
            stmts,
            notices: notices.by_ref().take((end.notices - last.notices) as usize).collect(),
            inlined: inlined.by_ref().take((end.inlined - last.inlined) as usize).collect(),
            globals: end.globals != last.globals,
            loads: loads.unwrap_or(Loads::Nothing),
        });
        last = end;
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

fn region(groups: &[Group<'_>], old: &[u8], new: &[u8], indented: bool) -> Region {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let rest = old.len().min(new.len()) - same;
    let tail = old.iter().rev().zip(new.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let changed_to = old.len() - tail;
    let moved = |at: usize| at + new.len() - old.len();
    let ends = |g: &Group| matches!(old[g.at.end as usize - 1], b';' | b'}' | b'/');
    let is_before = |i: &usize| {
        if indented {
            // Where the next line starts says that it ended, unless that is an
            // `@else`.
            return groups.get(i + 1).is_some_and(|next| next.at.start as usize + "@else".len() < same);
        }
        let end = groups[*i].at.end as usize;
        end < same || end == same && ends(&groups[*i])
    };
    let mut from = (0..groups.len()).take_while(is_before).count();
    // The line of the next statement is as it was, and so is the end of the one
    // before.
    let line = |at: usize| old[..at].iter().rposition(|&b| b == b'\n').map(|i| i + 1);
    let is_after = |g: &Group| g.at.start == NONE || line(g.at.start as usize).is_some_and(|line| line > changed_to);
    let to = from + groups[from..].iter().take_while(|g| !is_after(g)).count();
    let next = groups.get(to).filter(|g| g.at.start != NONE).map(|g| g.at.start as usize);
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

/// Why a compile starts from nothing.
pub type Lost = &'static str;

impl<'a> Engine<'a> {
    /// Records from now on.
    pub fn record(&mut self) {
        self.vars.recorder.on = true;
        self.files.known = Some(Default::default());
        self.watch = Some(Box::default());
    }

    /// Why the next compile cannot use this one, if so.
    pub fn lost(&self) -> Option<Lost> {
        self.vars.recorder.lost
    }

    /// How much memory the output takes. Together with that of the values this
    /// is most of what earlier compiles leave.
    pub fn size(&self) -> usize {
        self.sheet.size()
    }

    /// Gives a file another text, or takes it away.
    pub fn edit(&mut self, path: &str, bytes: Option<&[u8]>) {
        self.files.edit(&mut self.v, path, bytes);
    }

    /// Forgets what was said about files that have another text now.
    fn forget_changed(&mut self) {
        for path in std::mem::take(&mut self.files.known.as_mut().unwrap().changed) {
            let url = url::of_file(self.v.text(path));
            self.said.forget(&url, path, &mut self.watch);
        }
    }

    /// Compiles, for the first time or again.
    pub fn compile_again(&mut self, entry: &str) -> R<(String, Option<Map>)> {
        self.files.start_over();
        self.vars.start_over();
        self.sheet.start_over();
        self.said.start_over(&mut self.vars.recorder.heard);
        self.start_run();
        let watch = self.watch.as_mut().unwrap();
        (watch.ran, watch.all, watch.inside) = (0, 0, false);
        watch.sources.iter_mut().for_each(|s| (s.times, s.is_new) = (0, false));
        self.run(entry)
    }

    /// How many statements there are, and how many of these ran.
    pub fn counts(&self) -> (usize, usize) {
        self.watch.as_ref().map_or((0, 0), |w| (w.all, w.ran))
    }

    // ---- running --------------------------------------------------------

    fn source(&mut self, number: usize) -> &mut Source<'a> {
        &mut self.watch.as_mut().unwrap().sources[number]
    }

    /// Runs a file that is `parsed`.
    pub(super) fn play(&mut self, number: usize) -> R<()> {
        let groups = std::mem::take(&mut self.source(number).groups);
        let said = groups.iter().try_for_each(|group| self.say_notices(&group.notices));
        let links = groups.iter().rposition(|g| g.loads == Loads::Module).map_or(0, |i| i + 1);
        let recorded = !self.watch.as_ref().unwrap().inside;
        let mut run = if recorded { self.start_file(number) } else { FileRun::default() };
        run.units.resize_with(groups.len(), Unit::default);
        let settled = std::mem::take(&mut self.vars.links.settled);
        let mut done = said;
        for (i, (group, unit)) in groups.iter().zip(&mut run.units).enumerate() {
            if done.is_err() {
                break;
            }
            if i == links {
                self.settle();
            }
            done = if group.loads == Loads::Nothing {
                if recorded { self.step(group.stmts, unit) } else { self.exec(group.stmts).map(drop) }
            } else {
                let settled = std::mem::take(&mut self.vars.links.settled);
                let done = self.exec(group.stmts).map(drop);
                self.vars.links.settled = settled;
                done
            };
        }
        self.vars.links.settled = settled;
        let source = self.source(number);
        source.groups = groups;
        if recorded {
            let time = source.times - 1;
            source.runs[time] = run;
        }
        done
    }

    /// What the file did when it ran in this place the last time.
    fn start_file(&mut self, number: usize) -> FileRun {
        let frames: Vec<Span> = self.run.frames.iter().map(|f| f.at).collect();
        let source = self.source(number);
        source.times += 1;
        if source.runs.len() < source.times {
            source.runs.push(FileRun::default());
        }
        let mut run = std::mem::take(&mut source.runs[source.times - 1]);
        if run.frames != frames {
            // Messages say what loaded the file.
            let speaks = |unit: &&mut Unit| unit.said.iter().any(|say| say.text.is_some());
            run.units.iter_mut().filter(speaks).for_each(|unit| unit.fresh = true);
            run.frames = frames;
        }
        run
    }

    /// Nothing that follows brings other names in sight of the file.
    fn settle(&mut self) {
        for (by, number) in self.vars.settle_links(&self.v) {
            match by {
                Keeper::Expr(e) => self.ast.exprs[e as usize] = Expr::NsVar(number),
                Keeper::Call(call) => {
                    let call = &mut self.ast.calls[call as usize];
                    (call.whose, call.slot) = (Whose::Namespace, number);
                }
            }
        }
    }

    /// Runs a statement that loads nothing, or does what it did before.
    fn step(&mut self, stmts: Block, unit: &mut Unit) -> R<()> {
        let watch = self.watch.as_mut().unwrap();
        watch.all += 1;
        if !unit.fresh && self.vars.holds(&self.v, &unit.record) && self.said.can_repeat(&self.vars, &unit.said) {
            self.vars.repeat(&mut unit.record);
            self.said.repeat(&mut self.vars.recorder.heard, &unit.said);
            self.sheet.keep(&unit.printed);
            self.run.loaded.extend(&unit.loaded);
            return Ok(());
        }
        watch.ran += 1;
        watch.inside = true;
        // If it fails, all but what it set is of no use.
        unit.fresh = true;
        self.vars.start_record();
        self.said.start_unit(&mut self.ast);
        let (before, loaded) = (self.sheet.start_piece(), self.run.loaded.len());
        self.exec(stmts)?;
        self.watch.as_mut().unwrap().inside = false;
        let mut record = self.vars.end_record();
        record.vague |= std::mem::take(&mut self.sheet.looked);
        for (slot, value, origin) in &mut record.writes {
            // The same content is the same value for whoever reads it.
            let same = |w: &&(u32, V, u32)| w.0 == *slot && w.1 != *value && self.v.identical(w.1, *value);
            if let Some(before) = unit.record.writes.iter().find(same) {
                *value = before.1;
                self.vars.restore(*slot, *value, *origin);
            }
        }
        let said = self.said.end_unit(&mut self.vars.recorder.said);
        let (printed, loaded) = (self.sheet.printed_since(&before), self.run.loaded[loaded..].to_vec());
        *unit = Unit { fresh: false, record, said, printed, loaded };
        Ok(())
    }

    // ---- parsing --------------------------------------------------------

    /// The number in `Run::parsed` of a file for the running environment, parsed
    /// as it is now.
    pub(super) fn parsed_again(&mut self, path: u32, quiet: bool, imported: bool) -> R<usize> {
        let env = self.vars.current.env;
        let outside = self.vars.uses_of(env);
        let known = self.run.parsed.iter().position(|p| (p.path, p.env, p.quiet) == (path, env, quiet));
        let (text, syntax) = (self.files.text(&self.v, path), self.files.syntax(&self.v, path));
        if let (Some(number), Some(text)) = (known, text) {
            let source = &self.watch.as_ref().unwrap().sources[number];
            let same = source.outside == outside && source.syntax == syntax;
            let loads = self.files.host.loads();
            if same && (source.is_new || self.parse_region(number, text, env, imported)) {
                self.source(number).is_new = true;
                self.forget_changed();
                return Ok(number);
            }
            self.files.host.again_after(loads);
        }
        let file = self.files.open(&mut self.v, path, quiet)?;
        let copy = self.files.sources.last_copy();
        let parser = Parser::new(&mut self.v, &mut self.ast, &mut self.vars, &mut self.files, file, env, imported);
        let mut whole = parser.with_ends().file()?;
        self.forget_changed();
        let parsed = Parsed { path, env, quiet, block: whole.block, slots: whole.slots, own: whole.own };
        let groups = groups_of(&self.ast, &mut whole);
        let mut source = Source {
            text: file.text,
            copy,
            syntax,
            groups,
            outside,
            inside: whole.namespaces,
            spaces: whole.spaces,
            is_new: true,
            times: 0,
            runs: Vec::new(),
        };
        let watch = self.watch.as_mut().unwrap();
        let Some(number) = known else {
            self.run.parsed.push(parsed);
            watch.sources.push(source);
            return Ok(watch.sources.len() - 1);
        };
        self.run.parsed[number] = parsed;
        let old = &mut watch.sources[number];
        (source.times, source.runs) = (old.times, std::mem::take(&mut old.runs));
        for run in &mut source.runs {
            run.units.iter_mut().for_each(|unit| unit.fresh = true);
            // Not each of these runs has to come again.
            run.units.resize_with(source.groups.len(), Unit::default);
        }
        *old = source;
        Ok(number)
    }

    /// Parses the statements again that changed. Returns whether that is all
    /// there is to do. It asks for the files of blocks in the order of the whole
    /// file.
    fn parse_region(&mut self, number: usize, text: &'a str, env: u32, imported: bool) -> bool {
        let mut source = &mut self.watch.as_mut().unwrap().sources[number];
        let (old, path, syntax) = (source.text, self.run.parsed[number].path, source.syntax);
        let mut inlined = |groups: &[Group<'a>]| {
            groups.iter().flat_map(|g| &g.inlined).all(|inlined| self.files.is_same(&mut self.v, inlined))
        };
        if std::ptr::eq(old, text) {
            return inlined(&source.groups);
        }
        if old.starts_with('\u{feff}') || text.starts_with('\u{feff}') {
            return false;
        }
        let Region { groups, old: before, new, stop } =
            region(&source.groups, old.as_bytes(), text.as_bytes(), syntax == Syntax::Sass);
        let bound = |g: &Group| g.globals || g.loads == Loads::Module;
        // Nothing but these may come before a `@use`.
        let uses = source.groups[groups.end..].iter().any(|g| g.loads == Loads::Module);
        if uses || source.groups[groups.clone()].iter().any(bound) || !inlined(&source.groups[..groups.start]) {
            return false;
        }
        let start = self.files.sources.reserve(new.end - new.start);
        let Parsed { slots, own, quiet, .. } = self.run.parsed[number];
        let file = File { path, text, base: start.wrapping_sub(new.start), syntax, quiet };
        let env = own.map_or(env, |own| own.env);
        let parser = Parser::new(&mut self.v, &mut self.ast, &mut self.vars, &mut self.files, file, env, imported);
        let part = Part { from: new.start as usize, stop, slots, namespaces: &source.inside, spaces: source.spaces };
        let Ok(mut whole) = parser.region(part) else { return false };
        let fresh = groups_of(&self.ast, &mut whole);
        source = &mut self.watch.as_mut().unwrap().sources[number];
        if fresh.iter().any(bound) || fresh.last().is_some_and(|g| g.at.end > new.end) {
            return false;
        }
        let mut after = source.groups[groups.end..].iter().flat_map(|g| &g.inlined);
        if !after.all(|inlined| self.files.is_same(&mut self.v, inlined)) {
            return false;
        }
        self.files.sources.replace(source.copy, text, before.clone(), new.clone(), start);
        self.run.parsed[number].slots = whole.slots;
        (source.text, source.spaces) = (text, whole.spaces);
        for run in &mut source.runs {
            let mut gone = run.units.splice(groups.clone(), fresh.iter().map(|_| Unit::default())).collect::<Vec<_>>();
            // What the old ones set may be the same again.
            let units = run.units[groups.start..].iter_mut().zip(&mut gone);
            units.take(fresh.len()).for_each(|(unit, gone)| std::mem::swap(&mut unit.record, &mut gone.record));
        }
        for g in source.groups[groups.end..].iter_mut().filter(|g| g.at.start != NONE) {
            let moved = |at: u32| at - before.end + new.end;
            g.at = moved(g.at.start)..moved(g.at.end);
        }
        source.groups.splice(groups, fresh);
        true
    }
}

impl<'a> Watch<'a> {
    /// Everything that statements said.
    pub(super) fn said<'w>(&'w mut self) -> impl Iterator<Item = &'w mut Say> + use<'w, 'a> {
        let runs = self.sources.iter_mut().flat_map(|s| &mut s.runs);
        runs.flat_map(|r| &mut r.units).flat_map(|unit| &mut unit.said)
    }
}

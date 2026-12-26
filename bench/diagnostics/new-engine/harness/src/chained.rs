//! Looks for rebuilds that give something else than a whole compile. Each
//! session writes a few small stylesheets that load each other, and changes them
//! at random again and again. Most errors only show after several edits that go
//! together, so an edit is not taken back, as it is in rebuild.rs.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

use crate::{
    crash::{Random, caught, note_places},
    rebuild::same,
};
use new_engine::host::{Context, Importer, Loaded, Syntax};
use new_engine::{Edits, Failure, FileTree, Message, Messages, Options, Output, Style, Work};

const ENTRY: &str = "/a.scss";

/// Each loads only later ones, so that there is no loop.
const NAMES: [&str; 6] = ["a", "x", "y", "m", "n", "o"];

/// A module that never changes. The others all start with `START`.
const LIBRARY: &str = "\
$n: 0;
@function f($x) { @return $x + 1; }
@mixin mx($x) { m: $x; @media print { mm: $x; } }
@mixin wrap { .wr { a: 1; } @media print { @content; } @content; }
";
const START: &str = "@use 'sass:meta';\n@use 'sass:selector';\n@use 'lib';\n";
/// This comes after what loads modules.
const VARIABLE: &str = "$v: 0 !default;\n";

// In all that follows, [one|two] is one of these at random, and [name] is what
// `Writer::pick` has for it.

const SELECTORS: &str = "[.p|.q|.r|%h|.p .q|.q > .r|.p.r|.s:not(.p)|.p, .r]";
const TARGETS: &str = "[.p|.q|.r|%h|.s]";
const QUERIES: &str = "[print|(width > 1px)|screen]";
const DECLARATIONS: [&str; 4] = ["a: $v;", "b: [0|1|2|3];", "c: lib.f($v);", "@include lib.mx($v);"];

const USES: [&str; 5] = [
    "@use '[file]';",
    "@use '[file]' as u[0|1|2|3|4|5|6|7|8];",
    "@forward '[file]' hide $v, $z-v;",
    "@forward '[file]' hide $v;",
    "@forward '[file]' as z-*;",
];

/// Those that are here twice come up more often.
const COMMON: [&str; 20] = [
    "[selector] { [declaration] }",
    "[selector] { [declaration] }",
    "[.e|.g|.q|.p .k] { @extend [target] !optional; }",
    "[.e|.g|.q|.p .k] { @extend [target] !optional; }",
    "[.e|.g|.r] { [declaration] @extend [target] !optional; }",
    "@media [query] { [selector] { [declaration] } }",
    "@media [query] { [selector] { [declaration] } .g { @extend [.p|.p|.p|.p.r|.q|.q|.r|.s|%h] !optional; } }",
    "[selector] { [declaration] @media [query] { [declaration] .q & { b: 7; } } }",
    "$v: [0|1|2|3|4];",
    "/* c[0|1|2] */",
    "[selector] { .r { [declaration] } &.q { b: 2; } }",
    "@supports (a: b) { [selector] { [declaration] } }",
    "@import url(u[0|1|2].css);",
    "@import '[file]';",
    "@import '[file]';",
    "[selector] { [declaration] @import '[file]'; b: 3; }",
    "[selector] { .p { [declaration] } @include meta.load-css('[file]'); .r { b: 4; } }",
    "@media [query] { @import '[file]'; [selector] { [declaration] } }",
    "@include meta.load-css('[file]');",
    "@media [query] { [selector] { @include meta.load-css('[file]'); } }",
];

/// Some of these are errors.
const RARE: [&str; 14] = [
    "[selector] { [declaration] &-z { [declaration] } + .q { b: 5; } }",
    "[selector] { .k { @at-root .r { [declaration] } @at-root { .p & { b: 6; } } } }",
    "@each $i in 1, 2 { .r-#{$i} { b: $i; @extend [target] !optional; } .q { b: $i + $v; } }",
    "@if $v > 1 { [selector] { [declaration] } } @else { .g { @extend [target] !optional; } }",
    "@include lib.wrap { [selector] { [declaration] } .e { @extend [target] !optional; } }",
    "[selector] { @include lib.wrap { [declaration] .r { b: 9; } } }",
    ".x { [declaration] @extend [target] !optional; y: $none; }",
    "[selector] { [declaration]",
    "[selector] { @extend .never; }",
    ".w { $v: 3 !global; [declaration] }",
    "@keyframes k { from { b: $v; } to { b: 2; } }",
    "%h { [declaration] .r { b: 1; } } .g { @extend %h; }",
    "@media [query] { .p { [declaration] } @media (height > 2px) { [selector] { b: 8; } } }",
    ".c { s: '#{&}'; t: selector.extend('.p .q', '.q', '[target]'); } @warn 'w' + $v;",
];

/// Writes random parts of stylesheets.
struct Writer(Random);

impl Writer {
    fn below(&mut self, n: usize) -> usize {
        self.0.below(n)
    }

    /// Fills in the brackets of a pattern. `later` are the files to load.
    fn fill(&mut self, pattern: &str, later: &[&str]) -> String {
        let mut parts = pattern.split('[');
        let mut text = parts.next().unwrap().to_owned();
        for part in parts {
            let (what, rest) = part.split_once(']').unwrap();
            text += &self.pick(what, later);
            text += rest;
        }
        text
    }

    fn pick(&mut self, what: &str, later: &[&str]) -> String {
        match what {
            "selector" => self.fill(SELECTORS, later),
            "target" => self.fill(TARGETS, later),
            "query" => self.fill(QUERIES, later),
            "declaration" => {
                let pattern = DECLARATIONS[self.below(DECLARATIONS.len())];
                self.fill(pattern, later)
            }
            "file" => later[self.below(later.len())].to_owned(),
            choices => {
                let choices: Vec<_> = choices.split('|').collect();
                choices[self.below(choices.len())].to_owned()
            }
        }
    }

    /// Less than `most` lines that load modules, or none in the last file.
    fn uses(&mut self, most: usize, later: &[&str]) -> Vec<String> {
        let count = if later.is_empty() { 0 } else { self.below(most) };
        (0..count)
            .map(|_| {
                let pattern = USES[self.below(USES.len())];
                self.fill(pattern, later)
            })
            .collect()
    }

    fn statement(&mut self, later: &[&str]) -> String {
        let patterns = if self.below(3) == 0 { &RARE[..] } else { &COMMON[..] };
        loop {
            let pattern = patterns[self.below(patterns.len())];
            if !later.is_empty() || !pattern.contains("[file]") {
                return self.fill(pattern, later);
            }
        }
    }

    fn files(&mut self) -> Vec<File> {
        let mut file = |later| {
            let uses = self.uses(2, later);
            let count = 2 + self.below(4);
            File { uses, statements: (0..count).map(|_| self.statement(later)).collect() }
        };
        (0..NAMES.len()).map(|i| file(&NAMES[i + 1..])).collect()
    }

    fn edit(&mut self, files: &mut [File]) {
        let i = self.below(NAMES.len());
        let (later, statements) = (&NAMES[i + 1..], &mut files[i].statements);
        let count = statements.len();
        match self.below(8) {
            0 => files[i].uses = self.uses(3, later),
            1 if count > 1 => drop(statements.remove(self.below(count))),
            2 | 3 => statements.insert(self.below(count + 1), self.statement(later)),
            4 if count > 1 => statements.swap(self.below(count), self.below(count)),
            _ => statements[self.below(count)] = self.statement(later),
        }
    }
}

#[derive(Clone, PartialEq)]
struct File {
    uses: Vec<String>,
    statements: Vec<String>,
}

/// The files at one time, in the order of `NAMES`.
#[derive(Clone, PartialEq)]
struct State {
    files: Vec<File>,
    /// A file that the engine is told about even if it did not change.
    resent: Option<usize>,
}

/// Texts by path.
type Texts = BTreeMap<String, String>;

impl State {
    fn texts(&self) -> Texts {
        let line = |line: &String| format!("{line}\n");
        let text = |file: &File| {
            let (uses, statements) = (file.uses.iter().map(line), file.statements.iter().map(line));
            format!("{START}{}{VARIABLE}{}", uses.collect::<String>(), statements.collect::<String>())
        };
        let mut texts: Texts = self.files.iter().enumerate().map(|(i, file)| (path(i), text(file))).collect();
        texts.insert(format!("{LOAD_PATH}/_lib.scss"), LIBRARY.to_owned());
        texts
    }
}

/// Half of the files are here, which makes them dependencies of the others.
const LOAD_PATH: &str = "/l";

fn path(file: usize) -> String {
    match file {
        0 => ENTRY.to_owned(),
        1..3 => format!("/_{}.scss", NAMES[file]),
        _ => format!("{LOAD_PATH}/_{}.scss", NAMES[file]),
    }
}

/// Finds and loads files, and notes what it is asked. Only finds those in the
/// load path by their full URL, or if it is asked for what is not relative.
#[derive(Default)]
struct Disk {
    texts: RefCell<Texts>,
    asked: RefCell<Vec<String>>,
}

impl Importer for Disk {
    fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
        let from = context.containing_url();
        self.asked.borrow_mut().push(format!("{url} from {from:?}, @import: {}", context.from_import));
        let full = url.strip_prefix("file://");
        let (folder, name) = full.map_or(("", url), |path| path.rsplit_once('/').unwrap());
        let paths = [folder, if full.is_none() { LOAD_PATH } else { folder }].map(|f| format!("{f}/_{name}.scss"));
        let found = paths.iter().find(|path| self.texts.borrow().contains_key(*path));
        Ok(found.map(|path| format!("file://{path}")))
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        self.asked.borrow_mut().push(format!("load {url}"));
        let text = self.texts.borrow()[url.strip_prefix("file://").unwrap()].clone();
        // The map holds the text of a module without a URL.
        let source_map_url = (text != LIBRARY).then(|| url.to_owned());
        Ok(Some(Loaded { text, syntax: Syntax::Scss, source_map_url }))
    }
}

/// What happened in a session, so that it can happen again.
#[derive(Clone, PartialEq)]
struct Session {
    /// Whether an importer loads the entry and what is next to it.
    entry: bool,
    /// Whether an importer loads all files that nothing else loads.
    importer: bool,
    quiet_deps: bool,
    /// Whether nothing is said about each `@import`.
    silence: bool,
    source_map: bool,
    compressed: bool,
    states: Vec<State>,
}

/// What a rebuild did wrong.
struct Wrong {
    what: String,
    /// What it gave, and what a whole compile gives.
    details: String,
}

impl Session {
    /// Compiles the first state, and then those that `next` returns. It gets
    /// whether the last one was without error. Stops at the first wrong result.
    fn run(&self, next: &mut dyn FnMut(bool, Work) -> Option<State>) -> Option<Wrong> {
        let disk = Disk::default();
        let url = format!("file://{ENTRY}");
        let entry = if self.entry { &url } else { ENTRY };
        let options = Options {
            load_paths: &[LOAD_PATH.to_owned()],
            source_map: self.source_map,
            compressed: self.compressed,
            messages: Messages::Some,
            quiet_deps: self.quiet_deps,
            silence: if self.silence { &["import"] } else { &[] },
            importers: if self.importer { &[&disk] } else { &[] },
            entry: if self.entry { Some(&disk) } else { None },
            ..Options::default()
        };
        // The engine only knows about files that no importer loads.
        let start = |state: &State| {
            let mut texts = state.texts();
            disk.texts.replace(texts.clone());
            disk.asked.take();
            let is_hosted = |path: &str| self.importer && path != ENTRY || self.entry && !path.starts_with(LOAD_PATH);
            texts.retain(|path, _| !is_hosted(path));
            texts
        };
        let tree = |texts: &Texts| {
            let mut tree = FileTree::default();
            texts.iter().for_each(|(path, text)| tree.insert(path.clone(), text.clone().into_bytes()));
            tree
        };
        let mut wrong = None;
        let mut texts = start(&self.states[0]);
        let result = caught(|| {
            new_engine::watch(&tree(&texts), entry, &options, &mut |rebuilt, work| {
                let asked = disk.asked.take();
                let whole = new_engine::compile(&tree(&texts), entry, &options);
                let should_ask = disk.asked.take();
                let questions = if asked == should_ask { Ok(()) } else { Err("questions") };
                if let Err(what) = same(&rebuilt, &whole).and(questions) {
                    let [rebuilt, whole] = [(&rebuilt, &asked), (&whole, &should_ask)].map(|(r, a)| show(r, a, what));
                    let details = format!("The rebuild gives:\n{rebuilt}\nA whole compile gives:\n{whole}\n");
                    wrong = Some(Wrong { what: format!("other {what}"), details });
                    return None;
                }
                let state = next(whole.is_ok(), work)?;
                let resent = state.resent.map(path);
                let before = std::mem::replace(&mut texts, start(&state));
                let edited =
                    texts.iter().filter(|(path, text)| before[*path] != **text || resent.as_ref() == Some(path));
                Some(edited.map(|(path, text)| (path.clone(), Some(text.clone().into_bytes()))).collect::<Edits>())
            });
        });
        if let Err(crash) = result {
            let (what, details) = crash.split_once(": ").unwrap();
            wrong = Some(Wrong { what: what.to_owned(), details: format!("{details}\n") });
        }
        wrong
    }

    /// Goes through the same states once more.
    fn again(&self) -> Option<Wrong> {
        let mut states = self.states[1..].iter().cloned();
        self.run(&mut |_, _| states.next())
    }

    /// Makes a change if the same is still wrong after it.
    fn attempt(&mut self, what: &str, change: impl FnOnce(&mut Session)) -> bool {
        let mut new = self.clone();
        change(&mut new);
        let good = new != *self && !new.states.is_empty() && new.again().is_some_and(|wrong| wrong.what == what);
        if good {
            *self = new;
        }
        good
    }

    /// Leaves out all that is not needed for this to be wrong.
    fn shrink(&mut self, what: &str) {
        self.attempt(what, |new| new.entry = false);
        self.attempt(what, |new| new.importer = false);
        self.attempt(what, |new| new.quiet_deps = false);
        self.attempt(what, |new| new.silence = false);
        self.attempt(what, |new| new.source_map = false);
        self.attempt(what, |new| new.compressed = false);
        let parts: [fn(&mut File) -> &mut Vec<String>; 2] = [|file| &mut file.uses, |file| &mut file.statements];
        loop {
            let mut shorter = false;
            for i in (0..self.states.len()).rev() {
                shorter |= self.attempt(what, |new| drop(new.states.remove(i)));
            }
            for i in 0..self.states.len() {
                shorter |= self.attempt(what, |new| new.states[i].resent = None);
            }
            for file in 0..NAMES.len() {
                for lines in parts {
                    shorter |= self.shrink_lines(what, |state| lines(&mut state.files[file]));
                }
            }
            if !shorter {
                return;
            }
        }
    }

    /// Takes each line out of all states, or else out of one.
    fn shrink_lines(&mut self, what: &str, lines: impl Fn(&mut State) -> &mut Vec<String>) -> bool {
        let remove = |state: &mut State, line: &String| {
            let lines = lines(state);
            if let Some(at) = lines.iter().position(|other| other == line) {
                lines.remove(at);
            }
        };
        let mut shorter = false;
        let all: BTreeSet<String> = self.states.clone().iter_mut().flat_map(|state| lines(state).clone()).collect();
        for line in &all {
            shorter |= self.attempt(what, |new| new.states.iter_mut().for_each(|state| remove(state, line)))
                || (0..self.states.len()).any(|i| self.attempt(what, |new| remove(&mut new.states[i], line)));
        }
        shorter
    }

    /// The files of the first state, and what changes after it.
    fn show(&self) -> String {
        let mut text = String::new();
        for (on, how) in [
            (self.entry, "An importer loads the entry and what is next to it."),
            (self.importer, "An importer loads the files that nothing else loads."),
            (self.quiet_deps, "Nobody wants warnings about dependencies."),
            (self.silence, "Nobody wants warnings about @import."),
            (self.source_map, "It makes a source map."),
            (self.compressed, "The CSS is compressed."),
        ] {
            if on {
                writeln!(text, "{how}").unwrap();
            }
        }
        for (i, state) in self.states.iter().enumerate() {
            writeln!(text, "{}", if i == 0 { "At first:".to_owned() } else { format!("Edit {i}:") }).unwrap();
            for (n, file) in state.files.iter().enumerate() {
                let lines: Vec<_> = file.uses.iter().chain(&file.statements).cloned().collect();
                let is_new = if i == 0 { !lines.is_empty() } else { self.states[i - 1].files[n] != *file };
                if is_new || state.resent == Some(n) {
                    let lines = if lines.is_empty() { "nothing".to_owned() } else { lines.join(" ") };
                    writeln!(text, "  {}: {lines}", path(n)).unwrap();
                }
            }
        }
        text
    }
}

/// The part of a result that is wrong.
fn show(result: &Result<Output, Failure>, asked: &[String], what: &str) -> String {
    let text = |message: &Message| message.text(&Style::default());
    let messages = |messages: &[Message]| messages.iter().map(text).collect::<Vec<_>>().join("\n");
    match (what, result) {
        ("questions", _) => asked.join("\n"),
        ("messages", Ok(output)) => messages(&output.messages),
        ("files", Ok(output)) => output.loaded.join("\n"),
        ("map", Ok(output)) => {
            output.map.as_ref().map_or(String::new(), |map| format!("{}\n{}", map.sources.join("\n"), map.mappings))
        }
        (_, Ok(output)) => output.css.trim_end().to_owned(),
        (_, Err(failure)) => format!("{}\n{}", text(&failure.error), messages(&failure.messages)),
    }
}

/// How many compiles there were, how many of them after an edit and without
/// error, and how many of those used what the last one did.
#[derive(Default)]
struct Counts {
    all: AtomicUsize,
    good: AtomicUsize,
    rebuilt: AtomicUsize,
}

const EDITS: usize = 31;

/// Runs a new session. If something is wrong, returns a small example.
fn session(seed: u64, counts: &Counts) -> Option<String> {
    let mut writer = Writer(Random(seed));
    let files = writer.files();
    let mut session = Session {
        entry: writer.below(2) == 0,
        importer: writer.below(2) == 0,
        quiet_deps: writer.below(2) == 0,
        silence: writer.below(3) == 0,
        source_map: writer.below(2) == 0,
        compressed: writer.below(3) == 0,
        states: vec![State { files, resent: None }],
    };
    let mut states = session.states.clone();
    // Files without an error.
    let mut good: Vec<Vec<File>> = Vec::new();
    let wrong = session.run(&mut |is_good, work| {
        let mut files = states.last().unwrap().files.clone();
        counts.all.fetch_add(1, Relaxed);
        if is_good && states.len() > 1 {
            counts.good.fetch_add(1, Relaxed);
            counts.rebuilt.fetch_add(usize::from(work.whole.is_none()), Relaxed);
        }
        if is_good {
            good.push(files.clone());
        } else if writer.below(3) > 0 {
            // Most errors are taken back, so that most compiles are good.
            files = good.last().cloned().unwrap_or_else(|| writer.files());
        }
        if writer.below(12) == 0 && !good.is_empty() {
            files.clone_from(&good[writer.below(good.len())]);
        }
        if states.len() > EDITS {
            return None;
        }
        for _ in 0..1 + writer.below(2) {
            writer.edit(&mut files);
        }
        let resent = Some(writer.below(40)).filter(|file| *file < NAMES.len());
        states.push(State { files, resent });
        states.last().cloned()
    })?;
    session.states = states;
    session.shrink(&wrong.what);
    let details = session.again().map_or("It does not happen again.\n".to_owned(), |wrong| wrong.details);
    Some(format!("{}\n{}{details}", wrong.what, session.show()))
}

const WORKERS: usize = 8;

/// After this many wrong sessions no new ones start.
const ENOUGH: usize = 5;

/// Runs sessions with this seed and those after it. Fails if something is
/// wrong, or if there were too few rebuilds to tell.
pub fn run(seed: u64, sessions: usize) -> bool {
    note_places();
    let (next, counts, found) = (AtomicU64::new(0), Counts::default(), Mutex::new(Vec::new()));
    let work = || {
        while found.lock().unwrap().len() < ENOUGH {
            let i = next.fetch_add(1, Relaxed);
            if i >= sessions as u64 {
                return;
            }
            let seed = seed.wrapping_add(i);
            if let Some(example) = session(seed, &counts) {
                found.lock().unwrap().push((seed, example));
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work).unwrap();
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort();
    for (seed, example) in &found {
        println!("Seed {seed}: {example}");
    }
    if !found.is_empty() {
        println!(
            "Every file starts with this, and with its @use and @forward before the last line:\n{START}{VARIABLE}"
        );
        println!("{LOAD_PATH}/_lib.scss:\n{LIBRARY}");
    }
    let Counts { all, good, rebuilt } = counts;
    let (all, good, rebuilt) = (all.into_inner(), good.into_inner(), rebuilt.into_inner());
    println!("{all} compiles, {good} of them after an edit and without error, {rebuilt} real rebuilds");
    println!("{} sessions are wrong", found.len());
    let too_few = rebuilt * 4 < all;
    if too_few && found.is_empty() {
        println!("These are too few rebuilds to find anything");
    }
    found.is_empty() && !too_few
}

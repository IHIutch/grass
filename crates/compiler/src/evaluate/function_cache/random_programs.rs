//! Compiles random programs with the cache on and with it off, and expects the
//! same CSS, the same error and the same messages.
//!
//! Every program calls the same few functions over and over and changes
//! something in between that they might depend on. A change that nobody
//! reported to the [`Tracker`](super::Tracker) makes a later call reuse an
//! outdated result, which then shows up in the CSS.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    fmt::Write,
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
};

use codemap::SpanLoc;

use super::test_support::{count_hits, without_cache};
use crate::{Fs, Logger, Options};

const PROGRAMS: u64 = 400;
const ENTRY: &str = "input.scss";

/// Loading a file with `@use ... as *` or `@forward` can't change what an
/// earlier result depends on. Libraries load hundreds of such files.
#[test]
fn results_outlive_modules_that_other_files_load() {
    for rule in ["@use \"other\" as *;", "@forward \"other\";"] {
        let mut files = Files(BTreeMap::new());
        files.add(ENTRY, "@use \"one\"; @use \"two\";".to_owned());
        files.add(
            "_lib.scss",
            "$g: 1; @function f($x) { @return $x + $g; }".to_owned(),
        );
        files.add("_other.scss", "$other: 2;".to_owned());
        files.add("_one.scss", "@use \"lib\"; a { b: lib.f(1); }".to_owned());
        files.add(
            "_two.scss",
            format!("@use \"lib\"; {rule} a {{ c: lib.f(1); }}"),
        );

        let (outcome, hits) = count_hits(|| compile(&files));
        assert_eq!(
            outcome.text, "a {\n  b: 2;\n}\n\na {\n  c: 2;\n}\n",
            "{rule}"
        );
        assert_eq!(hits, 1, "{rule}");
    }
}

#[test]
fn random_programs_compile_the_same_without_the_cache() {
    let mut compiled = 0;
    let mut reused = 0;
    let mut hits = 0;

    for seed in 0..PROGRAMS {
        let files = Program::generate(seed);
        let expected = without_cache(|| compile(&files));
        let (actual, program_hits) = count_hits(|| compile(&files));

        // Both sides panicking alike is still a bug, just not one of the cache.
        let panicked = expected.panicked || actual.panicked;
        assert!(
            expected == actual && !panicked,
            "seed {seed}: the program {}\n\n{}\n{}\n\
             ===== without the cache\n{}\n===== with the cache\n{}",
            if panicked {
                "panics"
            } else {
                "compiles differently with the function cache; see its module docs"
            },
            first_difference(&expected.text, &actual.text),
            format_files(&files),
            expected.text,
            actual.text,
        );

        compiled += u64::from(expected.compiled);
        reused += u64::from(program_hits > 0);
        hits += program_hits;
    }

    // Programs that fail early, or never reuse a result, test nothing.
    assert!(
        compiled >= PROGRAMS * 9 / 10,
        "only {compiled} of {PROGRAMS} programs compile"
    );
    assert!(
        reused >= PROGRAMS * 9 / 10 && u64::from(hits) >= PROGRAMS * 20,
        "only {reused} of {PROGRAMS} programs reuse a result, {hits} times in total"
    );
}

/// All that can be observed about compiling a program.
#[derive(Debug, PartialEq)]
struct Outcome {
    /// The messages, followed by the CSS or the error.
    text: String,
    compiled: bool,
    panicked: bool,
}

fn compile(files: &Files) -> Outcome {
    let messages = Messages::default();
    let options = Options::default().fs(files).logger(&messages);
    let input = files.0[Path::new(ENTRY)].clone();
    let result = catch_unwind(AssertUnwindSafe(|| {
        crate::from_string_with_file_name(input, ENTRY, &options)
    }));

    let mut text = messages.0.take();
    let compiled = matches!(result, Ok(Ok(_)));
    let panicked = result.is_err();
    match result {
        Ok(Ok(css)) => text.push_str(&css),
        Ok(Err(error)) => text.push_str(&error.to_string()),
        Err(_) => text.push_str("(panic; the test's output has its message)"),
    }
    Outcome {
        text,
        compiled,
        panicked,
    }
}

fn first_difference(expected: &str, actual: &str) -> String {
    let (mut expected, mut actual) = (expected.lines(), actual.lines());
    loop {
        match (expected.next(), actual.next()) {
            (None, None) => return String::new(),
            (expected, actual) if expected != actual => {
                return format!(
                    "The first difference is\n  without the cache: {}\n  with the cache:    {}\n",
                    expected.unwrap_or("(nothing)"),
                    actual.unwrap_or("(nothing)"),
                );
            }
            _ => {}
        }
    }
}

fn format_files(files: &Files) -> String {
    let mut listing = String::new();
    for (path, contents) in &files.0 {
        let _ = writeln!(listing, "===== {}\n{contents}", path.display());
    }
    listing
}

#[derive(Debug, Default)]
struct Files(BTreeMap<PathBuf, String>);

impl Files {
    fn add(&mut self, name: &str, contents: String) {
        self.0.insert(PathBuf::from(name), contents);
    }
}

impl Fs for Files {
    fn is_dir(&self, _: &Path) -> bool {
        false
    }

    fn is_file(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        match self.0.get(path) {
            Some(contents) => Ok(contents.clone().into_bytes()),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }
}

#[derive(Debug, Default)]
struct Messages(RefCell<String>);

impl Messages {
    fn log(&self, kind: &str, location: &SpanLoc, message: &str) {
        let _ = writeln!(self.0.borrow_mut(), "{kind} {location}: {message}");
    }
}

impl Logger for Messages {
    fn debug(&self, location: SpanLoc, message: &str) {
        self.log("debug", &location, message);
    }

    fn warn(&self, location: SpanLoc, message: &str) {
        self.log("warning", &location, message);
    }
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut word = self.0;
        word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((word ^ (word >> 31)) % bound as u64) as usize
    }

    fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }

    fn number(&mut self) -> usize {
        1 + self.below(99)
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
}

/// The functions of every file, each of which only calls those before it.
/// Otherwise most programs would nest too deeply. The input itself never
/// declares `only`, so that it comes from an import or not at all, and
/// declares `later` late if ever.
const FUNCTIONS: [&str; 5] = ["later", "only", "h", "k", "f"];
const LATER: usize = 0;
const ONLY: usize = 1;
const H: usize = 2;

/// The variables that functions look for and may not find. Those that arrive
/// with an import are more likely, as nothing else changes them in most programs.
const PROBED_VARIABLES: [&str; 8] = ["a", "b", "late", "only", "only", "p-a", "p-only", "p-only"];

/// What a file sees of a module it loads with `@use`.
#[derive(Clone)]
struct Namespace {
    name: &'static str,
    /// What `@forward ... as` puts before the names of the members.
    prefix: &'static str,
    variables: Vec<&'static str>,
    functions: Vec<&'static str>,
    mixins: Vec<&'static str>,
}

/// Writes the contents of one file.
struct Writer<'a> {
    rng: &'a mut Rng,
    /// Whether to write `inspect()` instead of `meta.inspect()`. A file that
    /// does so may have no `@use`, and is then imported in another way.
    global_names: bool,
    /// The variables the file's functions can read.
    variables: &'static [&'static str],
    namespaces: Vec<Namespace>,
}

impl Writer<'_> {
    fn meta(&self, name: &str) -> String {
        if self.global_names {
            name.to_owned()
        } else {
            format!("meta.{name}")
        }
    }

    /// An expression for something a function's result can depend on. Evaluating
    /// it rarely fails, as most programs have to compile.
    fn dependency(&mut self, level: usize) -> String {
        let name = self.rng.pick(&PROBED_VARIABLES);
        let callable = self.rng.pick(&["h", "only", "later", "p-only", "p-h"]);
        let exists = |kind: &str| self.meta(&format!("{kind}-exists"));

        let mut choices = vec![
            format!("{}({name})", exists("variable")),
            format!("{}({name})", exists("global-variable")),
            format!("{}({callable})", exists("function")),
            format!("{}({callable})", exists("mixin")),
            // Can be shadowed by a function of the program.
            "grayscale(1)".to_owned(),
            "min(1, 2)".to_owned(),
        ];
        choices.extend(["$x", "$t", "\"#{&}\""].map(str::to_owned));
        for variable in self.variables {
            // Twice as likely as the rest: the program keeps changing them.
            choices.extend([format!("${variable}"), format!("${variable}")]);
        }
        let inspect = self.meta("inspect");
        for (index, callee) in FUNCTIONS[..level].iter().enumerate() {
            // An undeclared function is plain CSS, which can't take a map.
            let text = format!("{inspect}($x)");
            let argument = if index < H { &text } else { "$x" };
            choices.extend([
                format!("{callee}({argument})"),
                format!("p-{callee}({text})"),
                format!("{}(\"{callee}\", {argument})", self.meta("call")),
            ]);
        }
        if level > H {
            let (call, get) = (self.meta("call"), self.meta("get-function"));
            choices.push(format!("{call}({get}(\"h\"), $x)"));
        }
        if let Some(Namespace {
            name: namespace,
            prefix,
            variables,
            functions,
            ..
        }) = self.pick_namespace()
        {
            for variable in variables {
                choices.push(format!("{namespace}.${prefix}{variable}"));
            }
            for function in functions {
                choices.push(format!("{namespace}.{prefix}{function}($x)"));
            }
            for kind in ["global-variable", "function", "mixin"] {
                let exists = self.meta(&format!("{kind}-exists"));
                choices.push(format!("{exists}({prefix}{name}, \"{namespace}\")"));
            }
            if !self.global_names {
                for members in ["variables", "functions", "mixins"] {
                    choices.push(format!("map.keys(meta.module-{members}(\"{namespace}\"))"));
                }
                choices.push(format!("meta.module-variables(\"{namespace}\")"));
            }
        }

        format!("{inspect}(({}))", self.rng.pick(&choices))
    }

    fn pick_namespace(&mut self) -> Option<Namespace> {
        if self.namespaces.is_empty() {
            return None;
        }
        Some(self.rng.pick(&self.namespaces))
    }

    fn body(&mut self, level: usize) -> String {
        let number = self.rng.number();
        let name = self.rng.pick(&PROBED_VARIABLES);
        let inspect = self.meta("inspect");
        let statement = match self.rng.below(28) {
            0 => format!("@if $x == 1 {{ $t: {number}; }}"),
            1 => "$a: $x;".to_owned(),
            2 => format!("${name}: {number} !default; $t: ${name};"),
            3 => "@each $i in 1 2 { $t: $t + $i; }".to_owned(),
            4 => format!("@warn \"warn #{{{inspect}($x)}}\";"),
            5 => format!("@debug \"debug #{{{inspect}($x)}}\";"),
            6 => format!("$late: {number} !global;"),
            7 if self.variables.contains(&"count") => {
                "$count: $count + 1 !global; $t: $count;".to_owned()
            }
            8 if self.variables.contains(&"b") => {
                "@if $b > 80 { @error \"error #{$b}\"; }".to_owned()
            }
            9 => match self.pick_namespace() {
                Some(namespace) => format!(
                    "{}.${}{}: {number} !default;",
                    namespace.name,
                    namespace.prefix,
                    self.rng.pick(&namespace.variables)
                ),
                None => String::new(),
            },
            10..=17 => {
                let exists = self.meta("variable-exists");
                format!("@if {exists}({name}) {{ $t: ${name}; }}")
            }
            _ => String::new(),
        };
        let result: Vec<_> = (0..1 + self.rng.below(3))
            .map(|_| self.dependency(level))
            .collect();
        format!("$t: 0; {statement} @return {};", result.join(" "))
    }

    fn function(&mut self, level: usize) -> String {
        let parameters = match self.rng.below(8) {
            0 if self.variables.contains(&"b") => "$x, $y: $b",
            1 => "$x, $rest...",
            _ => "$x",
        };
        let name = FUNCTIONS[level];
        let body = self.body(level);
        format!("@function {name}({parameters}) {{ {body} }}\n")
    }

    fn uses(&self) -> String {
        let mut uses = String::new();
        if !self.global_names {
            uses.push_str("@use \"sass:meta\"; @use \"sass:map\";\n");
        }
        for namespace in &self.namespaces {
            let _ = writeln!(uses, "@use \"{}\";", namespace.name);
        }
        uses
    }

    /// The declarations of `l` and `o`.
    fn module(&mut self) -> String {
        let mut contents = self.uses();
        for variable in ["a", "b", "only"] {
            let number = self.rng.number();
            let default = if self.rng.one_in(3) { " !default" } else { "" };
            let _ = writeln!(contents, "${variable}: {number}{default};");
        }
        contents.push_str("$m: (a: 1);\n$count: 0;\n");
        for level in ONLY..FUNCTIONS.len() {
            contents.push_str(&self.function(level));
        }
        contents.push_str(
            "@mixin set-a($v) { $a: $v !global; }\n\
             @mixin set-only($v) { $only: $v !global; }\n\
             @mixin set-late($v) { $late: $v !global; }\n\
             @mixin only { c: d; }\n",
        );
        contents
    }

    /// Declarations that replace some of those of the file that imports them.
    fn partial(&mut self) -> String {
        let mut contents = self.uses();
        let number = self.rng.number();
        contents.push_str(&match self.rng.below(5) {
            0 => format!("$a: {number};\n"),
            1 => format!("$b: {number} !global;\n"),
            // Exists from here on, though it is never assigned.
            2 => "@if false { $late: 1 !global; }\n".to_owned(),
            3 => format!("$only: {number};\n"),
            _ => "@mixin only { c: d; }\n".to_owned(),
        });
        for _ in 0..self.rng.below(3) {
            let level = self.rng.below(FUNCTIONS.len());
            contents.push_str(&self.function(level));
        }
        contents
    }
}

/// How the module `mid` passes on the members of `l`.
#[derive(Clone, Copy, PartialEq)]
enum Forward {
    All,
    Prefix,
    Show,
    Hide,
    /// It loads `l` for itself.
    Nothing,
}

const MODULE_VARIABLES: [&str; 5] = ["a", "b", "m", "count", "only"];
const MODULE_MIXINS: [&str; 3] = ["set-a", "set-only", "set-late"];

struct Program {
    rng: Rng,
    forward: Forward,
    namespaces: Vec<Namespace>,
    /// The calls whose results are shown again after every change.
    calls: Vec<String>,
    /// Whether the input has imported a `@forward` that renames or hides
    /// members. Importing any other `@forward` after that panics (#140).
    imported_filtered: bool,
}

impl Program {
    fn generate(seed: u64) -> Files {
        let mut rng = Rng(seed);
        let mut files = Files::default();
        let l = Namespace {
            name: "l",
            prefix: "",
            variables: vec!["a", "b", "only"],
            functions: FUNCTIONS[ONLY..].to_vec(),
            mixins: MODULE_MIXINS.to_vec(),
        };

        let global_names = rng.one_in(3);
        let mut writer = Writer {
            rng: &mut rng,
            global_names,
            variables: &MODULE_VARIABLES,
            namespaces: Vec::new(),
        };
        files.add("_l.scss", writer.module());
        // Whether `$only` exists depends on the file that imports these.
        writer.variables = &MODULE_VARIABLES[..4];
        files.add("_partial.scss", writer.partial());
        writer.global_names = !global_names;
        files.add("_other.scss", writer.partial());
        writer.variables = &MODULE_VARIABLES;
        if writer.rng.one_in(2) {
            writer.namespaces.push(l.clone());
        }
        files.add("_o.scss", writer.module());

        let forward = rng.pick(&[
            Forward::All,
            Forward::All,
            Forward::Prefix,
            Forward::Prefix,
            Forward::Show,
            Forward::Hide,
            Forward::Nothing,
        ]);
        let mut mid = Namespace {
            name: "mid",
            ..l.clone()
        };
        let rule = match forward {
            Forward::All => "@forward \"l\";",
            Forward::Prefix => {
                mid.prefix = "p-";
                "@forward \"l\" as p-*;"
            }
            Forward::Show => {
                mid.variables = vec!["only"];
                mid.functions = vec!["only", "f"];
                mid.mixins = vec!["set-only"];
                "@forward \"l\" show $only, only, f, set-only;"
            }
            Forward::Hide => {
                mid.variables.retain(|name| *name != "a");
                mid.functions.retain(|name| *name != "h");
                "@forward \"l\" hide $a, h;"
            }
            Forward::Nothing => {
                mid.variables = vec!["own"];
                mid.functions = vec!["own"];
                mid.mixins = Vec::new();
                "@use \"l\" as *;"
            }
        };
        let mut writer = Writer {
            rng: &mut rng,
            global_names: true,
            variables: if forward == Forward::Nothing {
                &["own", "a", "only"]
            } else {
                &["own"]
            },
            namespaces: Vec::new(),
        };
        let own = writer.body(H);
        // An import calls the functions of the importing file before it makes
        // the forwarded members available.
        files.add(
            "_mid.scss",
            format!(
                "{rule}\n$own: 1;\n@function own($x) {{ {own} }}\n\
                 .mid {{ r: only(1) k(1) f(1); }}\n"
            ),
        );
        files.add("_top.scss", "@forward \"mid\" as q-*;\n".to_owned());
        files.add(
            "_css.scss",
            format!(
                "@use \"l\";\nl.$a: {};\n@include l.set-only({});\n\
                 .css {{ r: l.f(1); }}\n",
                rng.number(),
                rng.number()
            ),
        );

        let mut namespaces = Vec::new();
        for namespace in [
            Namespace {
                name: "o",
                ..l.clone()
            },
            l,
            mid,
        ] {
            if rng.one_in(2) {
                namespaces.push(namespace);
            }
        }
        let mut program = Program {
            rng,
            forward,
            namespaces,
            calls: Vec::new(),
            imported_filtered: false,
        };
        let input = program.input();
        files.add(ENTRY, input);
        files
    }

    fn writer(&mut self) -> Writer<'_> {
        Writer {
            global_names: self.rng.one_in(4),
            rng: &mut self.rng,
            variables: &["a", "b", "m", "list", "count"],
            namespaces: self.namespaces.clone(),
        }
    }

    fn input(&mut self) -> String {
        let mut input =
            String::from("@use \"sass:meta\"; @use \"sass:map\"; @use \"sass:list\";\n");
        for namespace in &self.namespaces {
            let _ = writeln!(input, "@use \"{}\";", namespace.name);
        }
        // `$a` and the other names they share are then variables of the module.
        match self.rng.below(8) {
            0 => input.push_str("@use \"l\" as *;\n"),
            1 if self.forward == Forward::All => input.push_str("@use \"mid\" as *;\n"),
            _ => {}
        }
        input.push_str("$a: 1; $b: 2; $m: (a: 1); $list: 1 2 3 4 5 6 7 8; $count: 0;\n");
        for level in H..FUNCTIONS.len() {
            input.push_str(&self.writer().function(level));
        }
        input.push_str(
            "@mixin set($v) { $a: $v !global; }\n\
             $reference: meta.get-function(\"f\");\n",
        );

        for _ in 0..6 {
            let call = self.call();
            self.calls.push(call);
        }
        // The first call of a kind may emit a deprecation warning, which
        // keeps its result from being reused.
        for _ in 0..3 {
            input.push_str(&self.show());
        }
        for _ in 0..4 + self.rng.below(5) {
            input.push_str(&self.change());
            input.push('\n');
            input.push_str(&self.show());
        }
        input
    }

    fn call(&mut self) -> String {
        let mut arguments = vec![
            "1", "1", "1", "2", "\"a\"", "red", "1px", "null", "$list", "(1 2)", "$count", "$a",
        ];
        let undeclared = ["only", "later", "p-only", "p-f", "q-p-only"];
        let function = match self.rng.below(12) {
            0 => "$reference".to_owned(),
            // An undeclared function is plain CSS, which can't take a map.
            1..=4 => {
                let argument = self.rng.pick(&arguments);
                return format!("{}({argument})", self.rng.pick(&undeclared));
            }
            5..=8 if !self.namespaces.is_empty() => {
                let namespace = self.rng.pick(&self.namespaces);
                format!(
                    "{}.{}{}",
                    namespace.name,
                    namespace.prefix,
                    self.rng.pick(&namespace.functions)
                )
            }
            _ => self.rng.pick(&FUNCTIONS[H..]).to_owned(),
        };
        arguments.push("$m");
        let argument = self.rng.pick(&arguments);
        if function == "$reference" {
            format!("meta.call({function}, {argument})")
        } else {
            format!("{function}({argument})")
        }
    }

    fn results(&self) -> String {
        self.calls
            .iter()
            .map(|call| format!("r: meta.inspect({call}); "))
            .collect()
    }

    fn show(&self) -> String {
        format!(".s {{ {}}}\n", self.results())
    }

    fn import(&mut self) -> &'static str {
        let file = self.rng.pick(&[
            "l", "o", "mid", "mid", "top", "partial", "partial", "other", "other",
        ]);
        let forwards = matches!(file, "mid" | "top");
        if !forwards {
            return file;
        }
        // Without a `@forward`, `mid` makes the variables of `l` global, which
        // conflicts with those of the input.
        let conflicts = file == "mid" && self.forward == Forward::Nothing;
        if conflicts || self.imported_filtered {
            return "partial";
        }
        self.imported_filtered = file == "top" || self.forward != Forward::All;
        file
    }

    /// Something that may change what the functions return.
    fn change(&mut self) -> String {
        let number = self.rng.number();
        let variable = self
            .rng
            .pick(&["a", "a", "b", "late", "only", "p-a", "p-only", "q-p-only"]);
        let results = self.results();
        match self.rng.below(27) {
            0 | 1 => format!("${variable}: {number};"),
            2 => format!("@if true {{ ${variable}: {number}; }}"),
            3 => format!("@each $i in 1 2 {{ $a: $i; .each {{ {results}}} }}"),
            4 => format!(".global {{ ${variable}: {number} !global; {results}}}"),
            5 => format!("@include set({number});"),
            6 => format!("@include meta.apply(meta.get-mixin(\"set\"), {number});"),
            7 => format!("$m: map.merge($m, (a: {number}, k{number}: 1));"),
            8 => self.rng.pick(&[
                format!("$list: list.append($list, {number});"),
                format!("$list: list.set-nth($list, 2, {number});"),
            ]),
            9 | 10 => {
                let level = self.rng.pick(&[LATER, H, H, H + 1, H + 2]);
                self.writer().function(level)
            }
            11 => {
                let name = self.rng.pick(&["grayscale", "min", "p-h", "p-only"]);
                format!("@function {name}($x...) {{ @return {number}; }}")
            }
            12 => format!(
                "@mixin {} {{ c: d; }}",
                self.rng.pick(&["later", "only", "h", "p-only"])
            ),
            13..=17 => format!("@import \"{}\";", self.import()),
            18 | 19 => {
                let file = self.import();
                format!(
                    ".nested {{ @import \"{file}\"; {results}${variable}: {number}; {results}}}"
                )
            }
            20 => "@include meta.load-css(\"css\");".to_owned(),
            21 => "$reference: meta.get-function(\"h\");".to_owned(),
            22 => format!(
                ".closure {{ $local: 1; \
                 @function inner($x) {{ @return $local $a h($x); }} \
                 r: meta.inspect(inner(1) inner(1)); \
                 $local: {number}; r: meta.inspect(inner(1)); \
                 $reference: meta.get-function(\"inner\") !global; {results}\
                 $local: 3; {results}}}"
            ),
            _ => match self.writer().pick_namespace() {
                Some(namespace) if self.rng.one_in(3) && !namespace.mixins.is_empty() => format!(
                    "@include {}.{}{}({number});",
                    namespace.name,
                    namespace.prefix,
                    self.rng.pick(&namespace.mixins)
                ),
                Some(namespace) => format!(
                    "{}.${}{}: {};",
                    namespace.name,
                    namespace.prefix,
                    self.rng.pick(&namespace.variables),
                    self.rng
                        .pick(&[number.to_string(), number.to_string(), "null".to_owned()])
                ),
                None => format!("$b: {number};"),
            },
        }
    }
}

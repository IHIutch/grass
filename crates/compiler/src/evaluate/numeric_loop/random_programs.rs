//! Compiles random loops with and without the interpreter, and expects the
//! same CSS, the same source map, the same error and the same messages.
//!
//! Most loops only compute with numbers. Some have one part that
//! [`run`](super::run) doesn't support, or that makes it give up depending on
//! where the variables are. The functions around the loops are called again
//! and again while globals change, so a loop that hides something from the
//! function cache makes a later call return an outdated result.

use std::{
    cell::RefCell,
    fmt::Write,
    panic::{catch_unwind, AssertUnwindSafe},
};

use codemap::SpanLoc;

use super::test_support::{count_loops, with_interpreter};
use crate::{Logger, Options};

const PROGRAMS: u64 = 400;
/// Every program is compiled without and with a source map.
const COMPILES: u64 = PROGRAMS * 2;

#[test]
fn random_loops_compile_the_same_with_the_interpreter() {
    let mut compiled = 0;
    let mut fast = 0;
    let mut loops = 0;

    for seed in 0..PROGRAMS {
        let input = Program::generate(seed);
        for source_map in [false, true] {
            let expected = with_interpreter(|| compile(&input, source_map));
            let (actual, program_loops) = count_loops(|| compile(&input, source_map));

            // Both sides panicking alike is still a bug, just not one of the
            // loops.
            let panicked = expected.panicked || actual.panicked;
            assert!(
                expected == actual && !panicked,
                "seed {seed}, source map {source_map}: the program {}\n\n{}\n\
                 ===== program\n{input}\n\
                 ===== with the interpreter\n{}\n===== without it\n{}",
                if panicked {
                    "panics"
                } else {
                    "compiles differently when loops run without the interpreter; \
                     see the docs of `numeric_loop`"
                },
                first_difference(&expected.text, &actual.text),
                expected.text,
                actual.text,
            );

            compiled += u64::from(expected.compiled);
            fast += u64::from(program_loops > 0);
            loops += u64::from(program_loops);
        }
    }

    // Programs that fail early, or whose loops the interpreter runs either
    // way, test nothing.
    assert!(
        compiled >= COMPILES * 8 / 10,
        "only {compiled} of {COMPILES} compiles succeed"
    );
    assert!(
        fast >= COMPILES * 8 / 10 && loops >= COMPILES * 4,
        "only {fast} of {COMPILES} compiles run a loop without the interpreter, \
         {loops} loops in total"
    );
}

/// All that can be observed about compiling a program.
#[derive(Debug, PartialEq)]
struct Outcome {
    /// The messages, followed by the CSS and the source map or by the error.
    text: String,
    compiled: bool,
    panicked: bool,
}

fn compile(input: &str, source_map: bool) -> Outcome {
    let messages = Messages::default();
    let options = Options::default().logger(&messages).source_map(source_map);
    let result = catch_unwind(AssertUnwindSafe(|| {
        crate::from_string_with_source_map(input, &options)
    }));

    let mut text = messages.0.take();
    let compiled = matches!(result, Ok(Ok(_)));
    let panicked = result.is_err();
    match result {
        Ok(Ok((css, map))) => {
            text.push_str(&css);
            if let Some(map) = map {
                text.push_str(&map.to_json(None, false));
            }
        }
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
                    "The first difference is\n  with the interpreter: {}\n  \
                     without it:           {}\n",
                    expected.unwrap_or("(nothing)"),
                    actual.unwrap_or("(nothing)"),
                );
            }
            _ => {}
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

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// The variables that count iterations, one for each level of nested loops.
/// Nothing else assigns them, so every loop ends.
const COUNTERS: [&str; 3] = ["i", "j", "k"];

/// The variables of every function and style rule with a loop. The loops
/// don't assign `$limit`.
const VARIABLES: [&str; 4] = ["a", "b", "x", "limit"];

/// Whether the variables that only exist inside a loop are visible after it.
const CREATED_EXIST: &str = "meta.variable-exists(\"t\") meta.variable-exists(\"own\")";

struct Program {
    rng: Rng,
    /// The unit of the variables around the current loop.
    unit: &'static str,
    /// Variables that certainly have a value at this point of the loop, apart
    /// from the counters.
    readable: Vec<&'static str>,
    /// The current loop still has to get its unsupported part.
    unsupported: bool,
}

impl Program {
    fn generate(seed: u64) -> String {
        let mut program = Program {
            rng: Rng(seed),
            unit: "",
            readable: Vec::new(),
            unsupported: false,
        };
        program.input()
    }

    fn input(&mut self) -> String {
        let mut input = String::from(
            "@use \"sass:math\"; @use \"sass:meta\";\n\
             $g: 1; $step: 2; $new: 3;\n\
             @function exact($n) {\n  \
             // Rounding to 10 digits hides small differences, and the sign of 0.\n  \
             @return meta.inspect($n ($n * 1e10 % 1) math.div(1, $n));\n}\n",
        );
        let functions = 2 + self.rng.below(2);
        let mut calls = String::new();
        for function in 0..functions {
            self.choose_unit();
            let _ = write!(
                input,
                "@function f{function}($a, $b) {{\n{}  \
                 @return exact($a) exact($b) exact($x) $done {CREATED_EXIST};\n}}\n",
                self.setup_and_loop()
            );
            for _ in 0..2 {
                let (a, b) = (self.number(), self.number());
                let _ = writeln!(calls, "  r: f{function}({a}, {b});");
            }
        }

        let _ = write!(input, ".s {{\n{calls}{calls}}}\n");
        for _ in 0..2 + self.rng.below(3) {
            let global = self.rng.pick(&["g", "step", "new"]);
            let value = 1 + self.rng.below(9);
            let change = match self.rng.below(3) {
                0 => format!("${global}: {value};"),
                1 => format!("@if true {{ ${global}: {value}; }}"),
                _ => format!(".change {{ ${global}: {value} !global; }}"),
            };
            let _ = write!(input, "{change}\n.s {{\n{calls}}}\n");
        }

        // Outside of functions, a loop can also emit CSS, and the source map
        // tells where the variables were last assigned.
        self.choose_unit();
        let (a, b) = (self.number(), self.number());
        let _ = write!(
            input,
            ".block {{\n  $a: {a}; $b: {b};\n{}  r: exact($a) exact($b) exact($x) $done {CREATED_EXIST};\n  \
             a: $a;\n  b: $b;\n  x: $x;\n}}\n\
             .globals {{ r: $g $step $new; }}\n",
            self.setup_and_loop()
        );
        input
    }

    fn choose_unit(&mut self) {
        self.unit = self.rng.pick(&["", "", "", "px", "px", "%", "foo"]);
    }

    /// Declares the variables that a loop uses, then runs one or two loops.
    fn setup_and_loop(&mut self) -> String {
        let mut text = format!(
            "  $x: {}; $limit: {}; $done: 0; $i: 0;\n",
            self.number(),
            self.number()
        );
        // Otherwise the inner loops' counters only live as long as the loop.
        if self.rng.one_in(2) {
            text.push_str("  $j: 0; $k: 0;\n");
        }
        for index in 0..1 + self.rng.below(2) {
            if index > 0 {
                text.push_str("  $i: 0;\n");
            }
            self.readable = VARIABLES.to_vec();
            self.unsupported = self.rng.one_in(3);
            let whole_loop = self.while_loop(0, 1);
            // The variables are then no longer in the innermost scope.
            if self.rng.one_in(8) {
                let _ = write!(text, "  @if true {{\n{whole_loop}  }}\n");
            } else {
                text.push_str(&whole_loop);
            }
        }
        text
    }

    fn while_loop(&mut self, level: usize, indent: usize) -> String {
        let counter = COUNTERS[level];
        let pad = "  ".repeat(indent);
        let times = self.rng.below(if level == 0 { 7 } else { 4 });
        let mut condition = match self.rng.below(4) {
            0 => format!("{times} > ${counter}"),
            1 => format!("(${counter} + 1 <= {times})"),
            _ => format!("${counter} < {times}"),
        };
        // Most loops should run more than once.
        if self.rng.one_in(4) {
            let comparison = self.comparison(level);
            condition = if self.rng.one_in(2) {
                format!("{condition} and {comparison}")
            } else {
                format!("({comparison}) and ({condition})")
            };
        }
        if self.unsupported && self.rng.one_in(6) {
            self.unsupported = false;
            let part = self.rng.pick(&[
                "and $g < 9",
                "and true",
                "and $i != 5",
                "and not ($i > 5)",
                "and ($i < 3 or $a < $b)",
                "and $a < 1in",
            ]);
            let _ = write!(condition, " {part}");
        }

        let body = self.statements(level, indent + 1, level == 0);
        format!("{pad}@while {condition} {{\n{body}{pad}  ${counter}: ${counter} + 1;\n{pad}}}\n")
    }

    /// The statements of a block. `unconditional` ones can create variables.
    fn statements(&mut self, level: usize, indent: usize, unconditional: bool) -> String {
        let pad = "  ".repeat(indent);
        let readable = self.readable.len();
        let mut text = String::new();
        let count = 1 + self.rng.below(4);
        let unsupported_at = self.rng.below(count);
        for index in 0..count {
            if self.unsupported && index == unsupported_at && self.rng.one_in(2) {
                self.unsupported = false;
                let _ = writeln!(text, "{pad}{}", self.unsupported_statement());
            }
            match self.rng.below(10) {
                0 | 1 if indent < 5 => {
                    let condition = self.comparison(level);
                    let body = self.statements(level, indent + 1, false);
                    let _ = write!(text, "{pad}@if {condition} {{\n{body}{pad}}}\n");
                }
                2 | 3 if level + 1 < COUNTERS.len() && indent < 5 => {
                    let _ = writeln!(text, "{pad}${}: 0;", COUNTERS[level + 1]);
                    text.push_str(&self.while_loop(level + 1, indent));
                }
                // A global `$new` exists too, but isn't what this assigns.
                4 | 5 if unconditional => {
                    let name = if self.rng.one_in(8) { "new" } else { "t" };
                    let _ = writeln!(text, "{pad}${name}: {};", self.expression(level, 0));
                    self.readable.push(name);
                }
                _ => {
                    let assignable = self.readable.clone();
                    let name = match self.rng.pick(&assignable) {
                        "limit" => "x",
                        name => name,
                    };
                    let _ = writeln!(text, "{pad}${name}: {};", self.expression(level, 0));
                }
            }
        }
        if !unconditional {
            self.readable.truncate(readable);
        }
        text
    }

    fn comparison(&mut self, level: usize) -> String {
        let operator = self.rng.pick(&["<", "<=", ">", ">="]);
        let left = self.expression(level, 1);
        let right = if self.rng.one_in(4) {
            // Equal to `left` according to `==`, but not to these operators.
            let sign = self.rng.pick(&["+", "-"]);
            format!("({left}) {sign} 0.000000000001")
        } else {
            self.expression(level, 1)
        };
        format!("{left} {operator} {right}")
    }

    /// An expression with the unit of the variables, unless it is a rare one
    /// that is an error or has another unit.
    fn expression(&mut self, level: usize, depth: usize) -> String {
        let readable = self.readable.clone();
        let variable = format!("${}", self.rng.pick(&readable));
        if depth > 2 {
            return variable;
        }
        let left = match self.rng.below(12) {
            0 => return self.number(),
            1 | 2 => return variable,
            3 => format!("({})", self.expression(level, depth + 1)),
            _ => variable,
        };
        if self.rng.one_in(3) {
            let factor = match self.rng.below(4) {
                0 => format!("${}", COUNTERS[self.rng.below(level + 1)]),
                _ => self.magnitude().to_owned(),
            };
            return format!("{left} * {factor}");
        }
        let right = match self.rng.below(6) {
            0 => format!("${}", COUNTERS[self.rng.below(level + 1)]),
            1 => format!("({})", self.expression(level, depth + 1)),
            2 | 3 => self.number(),
            _ => self.magnitude().to_owned(),
        };
        format!("{left} {} {right}", self.rng.pick(&["+", "-"]))
    }

    fn magnitude(&mut self) -> &'static str {
        self.rng.pick(&[
            "0",
            "-0",
            "(0 * -1)",
            "1",
            "-1",
            "2",
            "3",
            "0.1",
            "0.7",
            "-1.5",
            "10",
            "0.00000000005",
            "1e-300",
            "1e300",
            "-1e300",
            "123456789.987654321",
            // Infinity and NaN
            "(1e300 * 1e300)",
            "(1e300 * 1e300 * 0)",
        ])
    }

    /// A number that usually has the unit of the variables.
    fn number(&mut self) -> String {
        let unit = if self.rng.one_in(60) {
            self.rng.pick(&["in", "s", "px"])
        } else {
            self.unit
        };
        let number = self.magnitude();
        match number.split_once(' ') {
            Some((first, rest)) => format!("{first}{unit} {rest}"),
            None => format!("{number}{unit}"),
        }
    }

    /// A statement that the interpreter has to run.
    fn unsupported_statement(&mut self) -> &'static str {
        self.rng.pick(&[
            "$x: $x * $g;",
            "$x: $x + $step;",
            "$a: $a + $g - $step;",
            "$g: $g + 1 !global;",
            "$new: $new + 1 !global;",
            "$a: $b !default;",
            "@if $a > $b { $new: 1; $done: $done + $new; }",
            "@if $a > $b { $own: 1; $done: $done + $own; }",
            "@if $i > 0 { $done: $done + $late; } $late: $i;",
            "$done: $a * $b;",
            "@if $a > $b { $done: 1; } @else { $done: 2; }",
            "@if $i > 2 { @warn \"warn #{$i}\"; }",
            "@debug \"debug #{$i} #{$a}\";",
            "@if $i > 4 { @error \"error #{$a}\"; }",
            "$x: $x % 7;",
            "$x: math.div($x, 3);",
            "$x: -$x;",
            "$x: max($x, $x);",
            "@each $n in 1 2 { $done: $done + $n; }",
            "/* comment #{$i} */",
            "// comment",
            "$done: $i == 2;",
            "$text: \"a\";",
            "@if $i > 5 { $x: $x + 1px + 1s; }",
        ])
    }
}

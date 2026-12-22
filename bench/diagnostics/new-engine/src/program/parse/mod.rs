//! SCSS parser. A whole file is parsed before any of it runs. Variables are
//! resolved to slots here, following Sass's scope rules.
//!
//! `cursor` walks over characters, `expr` uses it to parse text with
//! expressions, `conditions` uses both to parse what stands before the block of
//! `@media`, `@supports` and `@at-root` or after the URL of `@import`, and
//! `stmt` uses all of them to parse statements.

mod conditions;
mod cursor;
mod expr;
mod stmt;

use super::ast::*;
use crate::values::deprecated::Deprecation;
use crate::values::*;
use crate::vars::{Member, Vars};

struct Local {
    sym: u32,
    slot: u32,
    /// Global slot to fall back on, if the variable may not exist.
    global: u32,
    scope: u32,
}

/// Slots of one callable, or of a file's top-level blocks.
#[derive(Default)]
struct Frame {
    locals: Vec<Local>,
    next: u32,
    max: u32,
    scope: u32,
    /// What each open scope must do when it starts, mostly to clear slots.
    clears: Vec<Vec<Stmt>>,
    /// Open loops, outermost first.
    loops: Vec<OpenLoop>,
    /// Variables read or set inside loops while no local of that name was sure
    /// to exist.
    reads: Vec<u32>,
    /// Locals that hid another until their scope ended.
    hid: Vec<u32>,
    /// Variables that `!global` set in sight of a local of that name.
    passed: Vec<u32>,
    /// How many locals existed where the innermost content block starts.
    outside: usize,
    /// The `Sight::state` of each name that has one here. A content block has
    /// its own.
    states: Vec<(u32, u32)>,
}

/// A loop has one scope for all its rounds, so a variable set in the body can
/// be read earlier in the next round.
struct OpenLoop {
    scope: u32,
    /// Where its part of `reads` starts.
    reads: usize,
    carried: Vec<u32>,
}

/// In `Frame::reads`: any variable.
const ANY: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
enum In {
    File,
    Mixin,
    Function,
}

pub struct Parser<'e, 'a> {
    v: &'e mut Values<'a>,
    ast: &'e mut Ast,
    vars: &'e mut Vars,
    s: &'a [u8],
    src: &'a str,
    pub at: usize,
    module: u32,
    /// Offset of this file in the text of the whole program.
    base: u32,
    frame: Frame,
    kind: In,
    /// Inside a style rule, mixin, content block or unknown at-rule, where
    /// declarations may be written.
    declares: bool,
    /// Inside a style rule, mixin or content block.
    extends: bool,
    /// Only `@if` and loops enclose this point.
    flow_only: bool,
    /// `/` divides here.
    in_parens: bool,
    /// How many times it did although it could have separated numbers.
    paren_slashes: u32,
    /// In a function that is always a calculation.
    /// The operators of the last expression, where any but `/` count twice.
    operators: u32,
    /// Whether a `+` comes next that belongs to no number.
    lone_plus: bool,
    in_calc: bool,
    has_content: bool,
    /// Statements to add after the next one.
    after: Vec<Stmt>,
    tmp: Vec<Stmt>,
    tmp_spans: Vec<Span>,
    /// Where the last operand of an expression ended.
    operand_end: usize,
    /// The last `#{` or `...`.
    matched: (usize, usize),
    pool: Vec<Vec<u32>>,
    depth: u32,
    seen_non_use: bool,
    /// Inside the braces of `font: { ... }`.
    in_declaration: bool,
    /// Namespaces so far, with the name of the module if it is built in, and
    /// the rule each comes from.
    namespaces: Vec<(u32, Option<&'static str>, Span)>,
    /// Modules used with `as *`: the built-in ones, and whether there are others.
    star_builtins: Vec<&'static str>,
    stars: bool,
    /// Globals that `!global` sets below the top level.
    deep_globals: Vec<u32>,
    notices: Vec<Notice>,
    /// Those about the operators of an expression, which Dart Sass finds only
    /// after the first operand of the next one.
    late: Vec<Notice>,
}

impl<'e, 'a> Parser<'e, 'a> {
    pub fn new(
        v: &'e mut Values<'a>,
        ast: &'e mut Ast,
        vars: &'e mut Vars,
        src: &'a str,
        module: u32,
        base: u32,
    ) -> Self {
        Parser {
            v,
            ast,
            vars,
            s: src.as_bytes(),
            src,
            at: usize::from(src.starts_with('\u{feff}')) * 3,
            module,
            base,
            frame: Frame::default(),
            kind: In::File,
            declares: false,
            extends: false,
            flow_only: true,
            in_parens: false,
            paren_slashes: 0,
            operators: 0,
            lone_plus: false,
            in_calc: false,
            has_content: false,
            after: Vec::new(),
            tmp: Vec::with_capacity(64),
            tmp_spans: Vec::with_capacity(64),
            operand_end: 0,
            matched: (0, 0),
            pool: Vec::new(),
            depth: 0,
            seen_non_use: false,
            in_declaration: false,
            namespaces: Vec::new(),
            star_builtins: Vec::new(),
            stars: false,
            deep_globals: Vec::new(),
            notices: Vec::new(),
            late: Vec::new(),
        }
    }

    /// Notes something about `start..end` to warn about.
    #[cold]
    fn notice(&mut self, kind: impl Into<Option<Deprecation>>, start: usize, end: usize, what: What) {
        if self.v.tell {
            let marks = Marks::at(self.span(start, end));
            self.notices.push(Notice { kind: kind.into(), marks, what });
        }
    }

    /// Parses the file. Returns its statements, the slots they need and what
    /// to warn about.
    pub fn file(mut self) -> R<(Block, u32, Vec<Notice>)> {
        if self.s[self.at..].starts_with(b"@charset") {
            while self.at < self.s.len() && self.peek() != b';' {
                self.at += 1;
            }
            self.at += 1;
        }
        for (module, sym) in self.vars.remembered.clone() {
            if module == self.module {
                // No variable has a name like this.
                let name = format!("${}", self.v.text(sym));
                let slot = self.vars.slot(module, Member::Var, self.v.intern(&name));
                self.frame.states.push((sym, slot | REMEMBERED));
            }
        }
        let block = self.statements(true)?;
        Ok((block, self.frame.max, self.notices))
    }
}

//! SCSS parser. A whole file is parsed before any of it runs. Variables are
//! resolved to slots here, following Sass's scope rules.
//!
//! `cursor` walks over characters, `expr` uses it to parse text with
//! expressions, `conditions` uses both to parse what stands before the block of
//! `@media`, `@supports` and `@at-root` or after the URL of `@import`, and
//! `stmt` uses all of them to parse statements. `indented` has what is
//! different in `.sass` files, and `css` what is in `.css` files.

mod conditions;
mod css;
mod cursor;
mod expr;
mod indented;
mod stmt;

use super::ast::*;
use crate::files::{File, Files, Inlined};
use crate::host::Syntax;
use crate::values::deprecated::Deprecation;
use crate::values::*;
use crate::vars::{Member, Namespaces, Vars};
use indented::Indent;

/// How deep blocks and expressions may be nested. This many take less than the
/// 2 MB of stack that a thread has.
const MOST_LEVELS: u32 = 800;

#[derive(Clone)]
struct Local {
    sym: u32,
    slot: u32,
    /// Global slot to fall back on, if the variable may not exist.
    global: u32,
    scope: u32,
    /// `HID` and `PASSED`.
    marks: u8,
}

/// A block had another local variable of that name.
const HID: u8 = 1;
/// `!global` set the global one in sight of it.
const PASSED: u8 = 2;

/// Slots of one callable, or of a file's top-level blocks.
#[derive(Clone, Default)]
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
    /// Whether a block around this point imports a file with `@forward`, so
    /// that names may mean something from there.
    forwarding: bool,
    /// Whether this is the body of a mixin, but no content block in it.
    in_mixin: bool,
    /// The slot of the innermost block for `Stmt::DropForwards`, if it does.
    before_forwards: Option<u32>,
    /// How many locals existed where the innermost content block starts.
    outside: usize,
    /// Functions and mixins that the open blocks have defined.
    callables: Vec<LocalCallable>,
    /// Whether some block did. From then on no two variables share a slot,
    /// because a callable may outlive its block.
    unshared: bool,
}

#[derive(Clone)]
struct LocalCallable {
    member: Member,
    sym: u32,
    slot: u32,
    env: u32,
    scope: u32,
}

impl LocalCallable {
    /// The name, with `MIXIN` for a mixin.
    fn name(&self) -> u32 {
        self.sym | if self.member == Member::Mixin { MIXIN } else { 0 }
    }
}

/// A name in the body of a callable that a block defines. It may mean something
/// in the blocks around that, even if it comes after the definition there, so
/// it has to wait until they end.
struct Waiting {
    what: Name,
    sym: u32,
    /// Its slots so far, from the innermost block outwards.
    slots: Vec<u32>,
    /// The same for `Name::Variables` and `Name::Callables`, by name.
    all: Vec<(u32, Vec<u32>)>,
}

enum Name {
    /// Index into `sights`.
    Variable(u32),
    /// `!global` sets it.
    Global,
    /// What a call calls.
    Callable(Member, u32),
    /// Every variable: index into `in_sight`.
    Variables(usize),
    /// Every function and mixin: index into `callables_in_sight`.
    Callables(usize),
}

/// A loop has one scope for all its rounds, so a variable set in the body can
/// be read earlier in the next round.
#[derive(Clone)]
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

/// A file that was parsed.
pub struct Whole<'a> {
    pub block: Block,
    /// How many slots its statements need.
    pub slots: u32,
    /// What to warn about.
    pub notices: Vec<Notice>,
    /// Set for an imported file that uses modules.
    pub own: Option<Own>,
    /// Its top-level statements, if anyone asked.
    pub ends: Vec<End>,
    /// All that are in sight at its end.
    pub namespaces: Namespaces,
    /// The files that its blocks import, if anyone asked.
    pub inlined: Vec<Inlined<'a>>,
    /// Whether it is indented with spaces, if that is known.
    pub spaces: Option<bool>,
}

/// A part of a file whose text is another one than when that was parsed.
pub struct Part<'w> {
    pub from: usize,
    /// Where the next statement starts.
    pub stop: usize,
    /// How many are taken.
    pub slots: u32,
    /// See `Whole`.
    pub namespaces: &'w Namespaces,
    pub spaces: Option<bool>,
}

/// Where a statement at the top level of a file starts and ends in the file,
/// and how many statements of the tree, notices, variables that `!global` sets
/// and files that blocks import there are up to its end.
#[derive(Clone, Copy)]
pub struct End {
    pub start: u32,
    pub end: u32,
    pub stmts: u32,
    pub notices: u32,
    pub globals: u32,
    pub inlined: u32,
}

pub struct Parser<'e, 'a> {
    v: &'e mut Values<'a>,
    ast: &'e mut Ast,
    vars: &'e mut Vars,
    files: &'e mut Files<'a>,
    s: &'a [u8],
    src: &'a str,
    pub at: usize,
    indent: Indent,
    /// Whether the file is plain CSS.
    plain: bool,
    /// See `File::quiet`.
    quiet: bool,
    module: u32,
    env: u32,
    /// Whether this file is imported.
    imported: bool,
    /// Set for an imported file that uses modules.
    own: Option<Own>,
    /// This turned out too late.
    again: bool,
    /// The files that are being parsed, each in a block of the one before it.
    open: Vec<u32>,
    /// Offset of this file in the text of the whole program.
    base: u32,
    frame: Frame,
    kind: In,
    in_content: bool,
    /// Whether the callable being parsed is defined in a block.
    in_block: bool,
    waiting: Vec<Waiting>,
    /// Inside a style rule, mixin, content block or unknown at-rule, where
    /// declarations may be written.
    declares: bool,
    /// Inside a style rule, mixin or content block.
    extends: bool,
    /// Only `@if` and loops enclose this point.
    flow_only: bool,
    /// The scope that this file is imported into, if it uses modules and that
    /// is a block.
    shares_forwards: Option<u32>,
    /// One of them does.
    in_control: bool,
    /// `/` divides here.
    in_parens: bool,
    /// How many times it did although it could have separated numbers.
    paren_slashes: u32,
    /// How many operators the last expression had.
    operators: u32,
    /// Whether a `+` comes next that belongs to no number.
    lone_plus: bool,
    /// In a function that is always a calculation.
    in_calc: bool,
    has_content: bool,
    /// Statements to add after the next one.
    after: Vec<Stmt>,
    tmp: Vec<Stmt>,
    tmp_spans: Vec<Span>,
    /// Where the last operand of an expression ended.
    operand_end: usize,
    /// The last list that was read without brackets or parentheses around it.
    bare_list: u32,
    /// The last `#{` or `...`.
    matched: (usize, usize),
    pool: Vec<Vec<u32>>,
    depth: u32,
    /// The depth of the top level of this file.
    top: u32,
    seen_non_use: bool,
    /// Inside the braces of `font: { ... }`.
    in_declaration: bool,
    /// Inside a `@function` of CSS, whose `result` is not an expression.
    in_css_function: bool,
    /// Namespaces so far, with the name of the module if it is built in, and
    /// the rule each comes from.
    namespaces: Vec<(u32, Option<&'static str>, Span)>,
    /// Variables that `!global` sets.
    deep_globals: Vec<u32>,
    notices: Vec<Notice>,
    /// Only for `escaped_name`, to use its memory again.
    name: String,
    /// See `Whole`.
    ends: Option<Vec<End>>,
    inlined: Vec<Inlined<'a>>,
    /// Where the part of the file ends that is parsed.
    stop: usize,
}

impl<'e, 'a> Parser<'e, 'a> {
    pub fn new(
        v: &'e mut Values<'a>,
        ast: &'e mut Ast,
        vars: &'e mut Vars,
        files: &'e mut Files<'a>,
        file: File<'a>,
        env: u32,
        imported: bool,
    ) -> Self {
        let uses = vars.uses_of(env);
        let module = vars.module_of(env);
        Parser {
            v,
            ast,
            vars,
            files,
            s: file.text.as_bytes(),
            src: file.text,
            at: 0,
            indent: Indent::new(file.syntax == Syntax::Sass),
            plain: file.syntax == Syntax::Css,
            quiet: file.quiet,
            module,
            env,
            imported,
            own: None,
            again: false,
            open: vec![file.path],
            base: file.base,
            frame: Frame::default(),
            kind: In::File,
            in_content: false,
            in_block: false,
            waiting: Vec::new(),
            declares: false,
            extends: false,
            flow_only: true,
            shares_forwards: None,
            in_control: false,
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
            bare_list: NONE,
            matched: (0, 0),
            pool: Vec::new(),
            depth: 0,
            top: 0,
            seen_non_use: false,
            in_declaration: false,
            in_css_function: false,
            namespaces: uses.into_iter().map(|(ns, module)| (ns, module, Span(0, 0))).collect(),
            deep_globals: Vec::new(),
            notices: Vec::new(),
            name: String::new(),
            ends: None,
            inlined: Vec::new(),
            stop: usize::MAX,
        }
    }

    /// Also asks for the top-level statements.
    pub fn with_ends(mut self) -> Self {
        self.ends = Some(Vec::new());
        self
    }

    /// Parses the statements in a part of the file.
    pub fn region(mut self, part: Part) -> R<Whole<'a>> {
        (self.at, self.stop, self.seen_non_use) = (part.from, part.stop, true);
        (self.frame.next, self.frame.max) = (part.slots, part.slots);
        self.namespaces = part.namespaces.iter().map(|&(ns, module)| (ns, module, Span(0, 0))).collect();
        self.indent.spaces = part.spaces;
        self.ends = Some(Vec::new());
        let block = self.statements(true)?;
        if self.at != part.stop.min(self.s.len()) || self.again || self.frame.unshared {
            return self.err("");
        }
        Ok(self.whole(block))
    }

    fn whole(self, block: Block) -> Whole<'a> {
        let Parser { notices, own, inlined, .. } = self;
        let namespaces = self.namespaces.iter().map(|n| (n.0, n.1)).collect();
        let (slots, spaces) = (self.frame.max, self.indent.spaces);
        Whole { block, slots, notices, own, ends: self.ends.unwrap_or_default(), namespaces, inlined, spaces }
    }

    /// Notes something about `start..end` to warn about.
    fn notice(&mut self, kind: impl Into<Option<Deprecation>>, start: usize, end: usize, what: What) {
        let marks = Marks::at(self.span(start, end));
        self.notices.push(Notice { kind: kind.into(), marks, what });
    }

    /// Parses the file.
    pub fn file(mut self) -> R<Whole<'a>> {
        let block = self.whole_file()?;
        Ok(self.whole(block))
    }

    fn whole_file(&mut self) -> R<Block> {
        let (before, depth, flow) = (self.frame.clone(), self.depth, self.flow_only);
        self.at = usize::from(self.src.starts_with('\u{feff}')) * 3;
        let mut block = self.statements(true);
        if std::mem::take(&mut self.again) {
            self.frame = before.clone();
            self.at = 0;
            self.indent = Indent::new(self.indent.on);
            for list in [&mut self.tmp, &mut self.after] {
                list.clear();
            }
            self.tmp_spans.clear();
            self.notices.clear();
            self.deep_globals.clear();
            self.inlined.clear();
            if let Some(ends) = &mut self.ends {
                ends.clear();
            }
            (self.depth, self.flow_only, self.seen_non_use) = (depth, flow, false);
            self.has_own();
            block = self.statements(true);
        }
        if block.is_err() {
            // It may have stopped anywhere.
            self.frame = before;
        } else if self.own.is_some() {
            self.frame.outside = before.outside;
        }
        block
    }

    /// The file, which is imported, has namespaces of its own.
    fn has_own(&mut self) {
        self.env = self.vars.new_env(self.module);
        self.own = Some(Own { env: self.env, user: false, forwards: false });
        self.namespaces.clear();
        // Its environment does not know that a block is around it.
        self.flow_only = true;
        self.shares_forwards = (self.open.len() > 1).then_some(self.frame.scope);
        self.frame.outside = self.frame.locals.len();
    }

    /// At a `@use` or `@forward`.
    fn uses_modules(&mut self) -> R<()> {
        if self.imported && self.own.is_none() {
            if !self.tmp.is_empty() {
                // What came before may have looked at the wrong ones.
                self.again = true;
                return self.err("");
            }
            self.has_own();
        }
        Ok(())
    }

    /// Parses another file as a part of the block that is being parsed.
    fn other_file(&mut self, path: u32, quiet: bool) -> R<(Block, Vec<Notice>, Option<Own>)> {
        let file = self.files.open(self.v, path, quiet)?;
        let mut other = Parser::new(self.v, self.ast, self.vars, self.files, file, self.env, true);
        std::mem::swap(&mut other.frame, &mut self.frame);
        std::mem::swap(&mut other.waiting, &mut self.waiting);
        other.open.splice(..0, self.open.iter().copied());
        other.namespaces.clone_from(&self.namespaces);
        (other.depth, other.top, other.in_block) = (self.depth, self.depth, self.in_block);
        (other.flow_only, other.shares_forwards) = (self.flow_only, self.shares_forwards);
        let waiting = other.waiting.len();
        let block = other.whole_file();
        if block.is_err() {
            other.waiting.truncate(waiting);
        }
        std::mem::swap(&mut other.frame, &mut self.frame);
        std::mem::swap(&mut other.waiting, &mut self.waiting);
        let Parser { notices, own, mut inlined, .. } = other;
        self.inlined.append(&mut inlined);
        Ok((block?, notices, own))
    }
}

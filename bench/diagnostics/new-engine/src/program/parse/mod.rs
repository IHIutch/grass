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
use crate::files::{File, Files, Syntax};
use crate::values::deprecated::Deprecation;
use crate::values::*;
use crate::vars::{Member, Vars};
use indented::Indent;

/// How deep blocks and expressions may be nested. This many take less than the
/// 2 MB of stack that a thread has.
const MOST_LEVELS: u32 = 800;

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
    /// Whether a block around this point imports a file with `@forward`, so
    /// that names may mean something from there.
    forwarding: bool,
    /// Whether this is the body of a mixin, but no content block in it.
    in_mixin: bool,
    /// The slot of the innermost block for `Stmt::DropForwards`, if it does.
    before_forwards: Option<u32>,
    /// Variables that `!global` set in sight of a local of that name.
    passed: Vec<u32>,
    /// How many locals existed where the innermost content block starts.
    outside: usize,
    /// The `Sight::state` of each name that has one here. A content block has
    /// its own.
    states: Vec<(u32, u32)>,
    /// Functions and mixins that the open blocks have defined.
    callables: Vec<LocalCallable>,
    /// Whether some block did. From then on no two variables share a slot,
    /// because a callable may outlive its block.
    unshared: bool,
}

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
    files: &'e mut Files<'a>,
    s: &'a [u8],
    src: &'a str,
    pub at: usize,
    indent: Indent,
    /// Whether the file is plain CSS.
    plain: bool,
    /// Inside an expression, where plain CSS has no `//` comments.
    in_expression: bool,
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
    /// Where those of this file start.
    tmp_start: usize,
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
    /// Modules used with `as *`: the built-in ones, and whether there are others.
    star_builtins: Vec<&'static str>,
    stars: bool,
    /// Variables that `!global` sets, and where it first does.
    deep_globals: Vec<(u32, Span)>,
    notices: Vec<Notice>,
    /// Those about the operators of an expression, which Dart Sass finds only
    /// after the first operand of the next one.
    late: Vec<Notice>,
}

/// What the parser returns to after another file.
struct Part<'a> {
    s: &'a [u8],
    src: &'a str,
    at: usize,
    indent: Indent,
    plain: bool,
    base: u32,
    kind: In,
    top: u32,
    depth: u32,
    flags: [bool; 8],
    deep_globals: Vec<(u32, Span)>,
    notices: Vec<Notice>,
    late: Vec<Notice>,
    after: Vec<Stmt>,
    imported: bool,
    env: u32,
    own: Option<Own>,
    namespaces: Vec<(u32, Option<&'static str>, Span)>,
    star_builtins: Vec<&'static str>,
    stars: bool,
    flow_only: bool,
    shares_forwards: Option<u32>,
    /// How much there was of what only grows here.
    tmp: usize,
    locals: usize,
    next: u32,
    scope: u32,
    opened: [usize; 5],
    forwarding: (bool, Option<u32>),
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
        let (uses, star_builtins, stars) = vars.uses_of(env);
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
            in_expression: false,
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
            tmp_start: 0,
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
            star_builtins,
            stars,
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

    /// Parses the file. Returns its statements, the slots they need, what to
    /// warn about, and whether it is an imported file that uses modules.
    pub fn file(mut self) -> R<(Block, u32, Vec<Notice>, Option<Own>)> {
        self.start_file();
        self.known_states();
        let mut block = self.statements(true);
        if std::mem::take(&mut self.again) {
            self.frame = Frame::default();
            (self.tmp, self.tmp_spans, self.after) = Default::default();
            (self.notices, self.late, self.deep_globals) = Default::default();
            (self.depth, self.flow_only, self.seen_non_use) = (0, true, false);
            self.start_file();
            self.has_own();
            block = self.statements(true);
        }
        Ok((block?, self.frame.max, self.notices, self.own))
    }

    fn known_states(&mut self) {
        self.frame.states.clear();
        for (module, sym) in self.vars.remembered.clone() {
            if module != self.module {
                continue;
            }
            if self.depth > 0 {
                self.frame.next = self.frame.max;
                let slot = self.new_slot();
                self.frame.clears.last_mut().unwrap().push(Stmt::Clear(slot));
                self.frame.states.push((sym, slot));
                continue;
            }
            // No variable has a name like this.
            let name = match self.own {
                Some(own) => format!("${}${}", own.env, self.v.text(sym)),
                None => format!("${}", self.v.text(sym)),
            };
            let state = self.vars.slot(module, Member::Var, self.v.intern(&name)) | REMEMBERED;
            self.frame.states.push((sym, state));
            if self.own.is_some() {
                self.add_hidden(Stmt::Forget(state, NONE));
            }
        }
    }

    /// The file, which is imported, has namespaces of its own.
    fn has_own(&mut self) {
        self.env = self.vars.new_env(self.module);
        self.own = Some(Own { env: self.env, user: false, forwards: false });
        (self.namespaces, self.star_builtins, self.stars) = Default::default();
        // Its environment does not know that a block is around it.
        self.flow_only = true;
        self.shares_forwards = (self.open.len() > 1).then_some(self.frame.scope);
        self.frame.outside = self.frame.locals.len();
        self.known_states();
    }

    /// At a `@use` or `@forward`.
    fn uses_modules(&mut self) -> R<()> {
        if self.imported && self.own.is_none() {
            if self.tmp.len() > self.tmp_start {
                // What came before may have looked at the wrong ones.
                self.again = true;
                return self.err("");
            }
            self.has_own();
        }
        Ok(())
    }

    fn start_file(&mut self) {
        self.at = usize::from(self.src.starts_with('\u{feff}')) * 3;
        self.indent = Indent::new(self.indent.on);
        if !self.indent.on && self.s[self.at..].starts_with(b"@charset \"") {
            while self.at < self.s.len() && self.peek() != b';' {
                self.at += 1;
            }
            self.at += 1;
        }
    }

    /// Parses another file as a part of the block that is being parsed.
    fn other_file(&mut self, path: u32) -> R<(Block, Vec<Notice>, Option<Own>)> {
        let file = self.files.open(self.v, path)?;
        let done = self.parse_other(path, file, false);
        if std::mem::take(&mut self.again) {
            return self.parse_other(path, file, true);
        }
        done
    }

    /// `own` if the file is known to use modules.
    fn parse_other(&mut self, path: u32, file: File<'a>, own: bool) -> R<(Block, Vec<Notice>, Option<Own>)> {
        let part = Part {
            s: std::mem::replace(&mut self.s, file.text.as_bytes()),
            src: std::mem::replace(&mut self.src, file.text),
            at: self.at,
            indent: std::mem::replace(&mut self.indent, Indent::new(file.syntax == Syntax::Sass)),
            plain: std::mem::replace(&mut self.plain, file.syntax == Syntax::Css),
            base: std::mem::replace(&mut self.base, file.base),
            kind: std::mem::replace(&mut self.kind, In::File),
            top: std::mem::replace(&mut self.top, self.depth),
            depth: self.depth,
            flags: [
                self.declares,
                self.extends,
                self.in_control,
                self.has_content,
                self.seen_non_use,
                self.in_declaration,
                self.in_content,
                self.in_css_function,
            ],
            deep_globals: std::mem::take(&mut self.deep_globals),
            notices: std::mem::take(&mut self.notices),
            late: std::mem::take(&mut self.late),
            after: std::mem::take(&mut self.after),
            imported: std::mem::replace(&mut self.imported, true),
            env: self.env,
            own: self.own.take(),
            namespaces: self.namespaces.clone(),
            star_builtins: self.star_builtins.clone(),
            stars: self.stars,
            flow_only: self.flow_only,
            shares_forwards: self.shares_forwards,
            tmp: self.tmp.len(),
            locals: self.frame.locals.len(),
            next: self.frame.next,
            scope: self.frame.scope,
            opened: [
                self.frame.clears.len(),
                self.frame.loops.len(),
                self.frame.outside,
                self.frame.callables.len(),
                self.waiting.len(),
            ],
            forwarding: (self.frame.forwarding, self.frame.before_forwards),
        };
        (self.declares, self.extends, self.in_control, self.has_content) = (false, false, false, false);
        (self.seen_non_use, self.in_declaration, self.in_content, self.in_css_function) = (false, false, false, false);
        self.open.push(path);
        self.start_file();
        self.matched = (0, 0);
        let states = self.frame.states.clone();
        if own {
            self.has_own();
        }
        let start = std::mem::replace(&mut self.tmp_start, self.tmp.len());
        let block = self.statements(true);
        self.tmp_start = start;
        self.open.pop();
        (self.s, self.src, self.at, self.indent) = (part.s, part.src, part.at, part.indent);
        (self.plain, self.in_expression) = (part.plain, false);
        (self.base, self.kind, self.top) = (part.base, part.kind, part.top);
        [
            self.declares,
            self.extends,
            self.in_control,
            self.has_content,
            self.seen_non_use,
            self.in_declaration,
            self.in_content,
            self.in_css_function,
        ] = part.flags;
        self.matched = (0, 0);
        self.deep_globals = part.deep_globals;
        let notices = std::mem::replace(&mut self.notices, part.notices);
        (self.late, self.after) = (part.late, part.after);
        (self.imported, self.env) = (part.imported, part.env);
        (self.namespaces, self.star_builtins, self.stars) = (part.namespaces, part.star_builtins, part.stars);
        (self.flow_only, self.shares_forwards) = (part.flow_only, part.shares_forwards);
        self.frame.outside = part.opened[2];
        let own = std::mem::replace(&mut self.own, part.own);
        if own.is_some() {
            self.frame.states = states.clone();
        }
        if block.is_err() {
            // It may have stopped anywhere.
            self.depth = part.depth;
            self.tmp.truncate(part.tmp);
            self.tmp_spans.truncate(part.tmp);
            self.frame.locals.truncate(part.locals);
            (self.frame.next, self.frame.scope, self.frame.states) = (part.next, part.scope, states);
            self.frame.clears.truncate(part.opened[0]);
            self.frame.loops.truncate(part.opened[1]);
            self.frame.callables.truncate(part.opened[3]);
            self.waiting.truncate(part.opened[4]);
            (self.frame.forwarding, self.frame.before_forwards) = part.forwarding;
        }
        Ok((block?, notices, own))
    }
}

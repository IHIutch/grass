//! The syntax tree: flat arrays of small `Copy` nodes with 32-bit ids.

use crate::values::deprecated::Deprecation;
use crate::values::{Error, Marks, NONE, Op, Sep, Span, V};
use crate::vars::{Member, NsRef};

/// Text with interpolation: a run of `Ast::extra`. Each part is a string id,
/// or an expression id with `EXPR` set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tpl {
    pub start: u32,
    pub len: u32,
}
pub const EXPR: u32 = 1 << 31;
pub const NO_TPL: Tpl = Tpl { start: 0, len: 0 };

/// A run of `Ast::stmts`.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug)]
pub enum Expr {
    /// Index into `lits`.
    Lit(u32),
    Local(u32),
    /// A local that may turn out not to exist: slot, then global.
    Maybe(u32, u32),
    Global(u32),
    /// Any of several variables, the first that exists: index into `sights`.
    Sight(u32),
    /// Index into `ns_refs`.
    NsVar(u32),
    Bin(Op, u32, u32),
    /// A division that has to say it is deprecated once it has two numbers.
    /// It is an ordinary operation after that.
    Div(u32, u32),
    /// `/` between literals: divides, but remembers the operands.
    Slash(u32, u32),
    And(u32, u32),
    Or(u32, u32),
    Not(u32),
    Neg(u32),
    Pos(u32),
    UnaryDiv(u32),
    /// `if($condition, $a, $b)`: a run of three in `extra`.
    If(u32),
    /// The same with arguments that are not all in place: index into `calls`.
    UnevenIf(u32),
    /// `if(condition: value; ...)`: a run of such pairs. `else` is NONE.
    Branches(Tpl),
    /// A condition of `if()`. It is a boolean, or text for the browser.
    Condition(Condition, Tpl),
    /// Index into `calls`.
    Call(u32),
    /// A string: quoted, then a template.
    Text(bool, Tpl),
    /// Index into `lists`.
    List(u32),
    /// A run of (key, value) pairs in `extra`: start, number of pairs.
    Map(u32, u32),
    /// Parentheses, kept only where a calculation may need them.
    Paren(u32),
    /// Either of the last or an operation in plain CSS, which only allows them
    /// in calculations.
    NotCss(u32),
    Parent,
    /// A value as an unquoted string of its CSS.
    Css(u32),
}

/// What the parts of a condition are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// `sass(...)` with an expression.
    Sass,
    /// A template.
    Text,
    /// One condition.
    Not,
    Parens,
    /// Several conditions.
    And,
    Or,
}

#[derive(Clone, Copy)]
pub struct ListExpr {
    pub start: u32,
    pub len: u32,
    pub sep: Sep,
    pub brackets: bool,
}

#[derive(Clone, Copy)]
pub struct Args {
    /// Positional expressions in `extra`.
    pub start: u32,
    pub len: u32,
    /// (name, expression) pairs in `extra`.
    pub named: u32,
    pub named_len: u32,
    pub rest: u32,
    pub keyword_rest: u32,
}
pub const NO_ARGS: Args = Args { start: 0, len: 0, named: 0, named_len: 0, rest: NONE, keyword_rest: NONE };

#[derive(Clone, Copy)]
pub struct Call {
    /// The name as written, for plain CSS functions.
    pub name: u32,
    pub sym: u32,
    /// The environment of the file that contains the call.
    pub env: u32,
    /// Slot in the function or mixin table, or an index: see `Whose`.
    pub slot: u32,
    pub whose: Whose,
    pub args: Args,
    /// The call as written, without a content block.
    pub span: Span,
    /// Content block passed by `@include`, or NONE.
    pub content: u32,
    /// Text for a function whose name has interpolation.
    pub dynamic_name: Tpl,
    pub quick: Quick,
    /// Names a global function that a stylesheet might also define.
    pub global: bool,
    /// Its first run has to say that such functions are deprecated. After that
    /// it takes the shortcut `then`.
    pub fresh: bool,
    pub then: Quick,
    /// The last map a quick call searched for its literal key, and where the
    /// key was (NONE: not there).
    pub last_map: u32,
    pub last_at: u32,
}

/// Whose function or mixin a call names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// One that everybody sees.
    Global,
    /// One of another module: `Call::slot` is an index into `ns_refs`.
    Namespace,
    /// Perhaps one that a block defines: an index into `chains`.
    Block,
}

/// The slots that may hold a function or mixin where its name stands, from the
/// innermost block outwards, as a run of `extra`.
#[derive(Clone, Copy)]
pub struct Chain {
    pub slots: Tpl,
    /// The slot of the global one.
    pub global: u32,
    /// Like `Sight::state`, but for one of a block it holds its slot.
    pub state: u32,
}

/// Marks the name of a mixin.
pub const MIXIN: u32 = 1 << 31;

/// Marks a slot of the frame in which the running callable was defined.
pub const OUTER: u32 = 1 << 31;
/// Marks a slot of a `Chain` that a file with namespaces of its own fills. Dart
/// Sass overlooks that if it remembers where the name was before.
pub const FOREIGN: u32 = 1 << 30;

/// The commonest built-in functions, called with plain arguments. They skip
/// the general call unless a stylesheet defines a function of the same name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quick {
    No,
    MapGet,
    MapHasKey,
    TypeOf,
}

#[derive(Clone, Copy)]
pub struct Param {
    pub sym: u32,
    pub default: u32,
}

#[derive(Clone, Copy)]
pub struct Callable {
    pub name: u32,
    /// Its parameters, and the whole rule.
    pub params_span: Span,
    pub span: Span,
    pub params: u32,
    pub params_len: u32,
    pub rest: bool,
    pub body: Block,
    /// Slots its frame needs. Parameters come first, then the rest list.
    pub slots: u32,
    /// How many slots before those of a content block are a `Sight::state`,
    /// which start out empty.
    pub states: u32,
    /// The environment of its file.
    pub env: u32,
    pub has_content: bool,
    /// Whether some value refers to it. Only for those defined in a block.
    pub taken: bool,
    /// Where the frame of the block starts that it was defined in, or NONE. A
    /// block that runs again makes another callable.
    pub outer: u32,
}

#[derive(Clone, Copy)]
pub struct Each {
    pub vars: u32,
    pub vars_len: u32,
    pub list: u32,
    pub body: Block,
}

#[derive(Clone, Copy)]
pub struct For {
    pub slot: u32,
    pub from: u32,
    pub to: u32,
    pub inclusive: bool,
    pub body: Block,
}

/// Assignment whose target depends on what exists when it runs.
#[derive(Clone, Copy)]
pub struct SetMaybe {
    pub slot: u32,
    pub global: u32,
    pub value: u32,
    pub default: bool,
    /// In `@if` and loops outside any rule or callable, an existing global is
    /// assigned rather than shadowed.
    pub flow: bool,
}

/// The variables that a name may mean where it stands.
#[derive(Clone, Copy)]
pub struct Sight {
    /// Local slots in `extra`, from the innermost block outwards.
    pub slots: u32,
    pub len: u32,
    /// The slot to fall back on, or NONE if one of the others exists.
    pub global: u32,
    /// Where the engine keeps what Dart Sass remembers about the name, or NONE
    /// if that makes no difference: see `REMEMBERED`.
    pub state: u32,
}

/// Dart Sass remembers in which block it found a name. `!global` makes that the
/// global one if it had not looked before, and then a local one in sight goes
/// unnoticed. For such names a slot holds nothing until it looks, then whether
/// it remembers the global one. With this bit it is a global slot.
pub const REMEMBERED: u32 = 1 << 31;

/// The name under which it remembers a function or mixin, which no variable has.
pub fn callable_name(member: Member, name: &str) -> String {
    format!("{}{name}", if member == Member::Mixin { '@' } else { '(' })
}

/// The reverse.
pub fn remembered_callable(name: &str) -> Option<(Member, &str)> {
    match name.as_bytes()[0] {
        b'@' => Some((Member::Mixin, &name[1..])),
        b'(' => Some((Member::Function, &name[1..])),
        _ => None,
    }
}

/// Assignment to a name that may mean several variables.
#[derive(Clone, Copy)]
pub struct SetSight {
    pub sight: u32,
    /// The slot of the innermost block, for a new variable. With `global`, the
    /// global slot.
    pub own: u32,
    pub value: u32,
    pub default: bool,
    /// See `SetMaybe`.
    pub flow: bool,
    /// With `!global`.
    pub global: bool,
}

#[derive(Clone, Copy)]
pub struct Comment {
    pub text: Tpl,
    /// Column of `/*` in its source line.
    pub column: u32,
    pub span: Span,
}

#[derive(Clone, Copy)]
pub struct Decl {
    pub name: Tpl,
    pub value: u32,
    /// From its block if it has one. Otherwise only the end counts.
    pub span: Span,
}

/// An at-rule that means nothing to Sass.
#[derive(Clone, Copy)]
pub struct AtRule {
    pub name: Tpl,
    pub value: Tpl,
    pub body: Option<Block>,
    pub span: Span,
}

/// The span of a statement with a block starts at its `{`.
#[derive(Clone, Copy)]
pub enum Stmt {
    /// Index into `decls`.
    Decl(u32),
    /// A custom property; the value is an unquoted `Text`.
    CustomDecl(u32),
    /// `font: { ... }`: decl index, whose value may be NONE.
    NestedDecl(u32, Block),
    SetLocal(u32, u32),
    /// `!default` on a local that exists.
    DefaultLocal(u32, u32),
    SetGlobal(u32, u32),
    /// Whether it is at the top level, where `with` can replace the default.
    DefaultGlobal(u32, u32, bool),
    SetMaybe(u32),
    /// Index into `set_sights`.
    SetSight(u32),
    /// Dart Sass now remembers the local variable of a name, or the global one
    /// unless it remembers another: its `Sight::state`.
    Remember(u32, bool),
    /// The same for the global one before its `!default` at the top level, which
    /// does not look if a module used with `as *` has a value: state and slot.
    RememberDefault(u32, u32),
    /// A block ends that may have had a variable of that name, in the second
    /// slot. If so, it is no longer remembered. That is always so without one.
    Forget(u32, u32),
    /// Dart Sass remembers where it just defined a function or mixin: index
    /// into `chains`.
    LookUp(Member, u32),
    /// Before an assignment with `!global`, if anyone wants to know: warns if
    /// there is no such variable. The slot, the `sights` that a `!default` looks
    /// at first or `NONE`, and whether it is at the top level.
    NewGlobal(u32, u32, bool),
    SetNs(u32, u32, bool),
    /// An assignment to a variable of a built-in module, which fails. With `!default` it sees that there is a value and does nothing.
    SetBuiltIn(u32, bool),
    /// A block ends that imported files with `@forward`. The slot says how much
    /// was in sight before, if one of these `@import`s ran.
    DropForwards(u32),
    /// Forget a slot left over from an earlier iteration.
    Clear(u32),
    /// Selector text and body.
    Rule(Tpl, Block, Span),
    /// Run of (condition or NONE, body start, body length) in `extra`.
    If(u32, u32),
    Each(u32),
    For(u32),
    While(u32, Block),
    Include(u32),
    Content(u32),
    Return(u32),
    Media(Tpl, Block, Span),
    Supports(Tpl, Block, Span),
    /// Index into `at_rules`.
    At(u32),
    /// `@at-root` with a selector or without anything.
    AtRoot(Tpl, Block, Span),
    /// `@at-root (with: ...)` or `(without: ...)`.
    AtRootQuery(Tpl, Block),
    /// The name of a Sass file.
    Import(u32),
    /// The same in a block: index into `inlines`.
    Inline(u32),
    /// An `@import` for the browser: its URL with what follows.
    CssImport(Tpl, Span),
    Extend(Tpl, bool),
    Comment(u32),
    Warn(u32),
    Debug(u32),
    Error(u32),
    /// Slot, then callable.
    DefineMixin(u32, u32),
    DefineFunction(u32, u32),
    /// The same for either of them in a block, whose slot is a local one.
    DefineLocal(u32, u32),
    /// Index into `uses`.
    Use(u32),
    Forward(u32),
}

/// A file that an `@import` in a block loads. It was parsed there, because its
/// variables are those of the block.
pub struct Inline {
    /// The path, or NONE if there is no such file.
    pub path: u32,
    pub body: Block,
    /// What went wrong. That only counts if the `@import` runs.
    pub failed: Option<Box<Error>>,
    pub notices: Vec<Notice>,
    /// Set if the file uses modules.
    pub own: Option<Own>,
    /// If it has `@forward`, the local variables in sight of it, a run of
    /// (name, index into `sights`) in `extra`.
    pub visible: Tpl,
    /// And those of the same block after it, a run of (name, slot), which what
    /// it forwards replaces.
    pub here: Tpl,
    /// The same for functions, and for mixins with `MIXIN` set in the name.
    pub callables_here: Tpl,
    /// The slot for `Stmt::DropForwards`.
    pub before: u32,
    /// Whether the file that imports it uses modules too and is itself imported
    /// in this block.
    pub again: bool,
}

/// An imported file that uses modules.
#[derive(Clone, Copy)]
pub struct Own {
    /// Its environment.
    pub env: u32,
    /// Whether some of these are stylesheets.
    pub user: bool,
    pub forwards: bool,
}

/// Something in a file that Dart Sass warns about when the file starts to run.
pub struct Notice {
    pub kind: Option<Deprecation>,
    pub marks: Marks,
    pub what: What,
}

/// What the warning says.
#[derive(Clone, Copy)]
pub enum What {
    Text(&'static str),
    /// It suggests the modern form of a call of `if()`.
    If,
    /// It shows the two ways to read an operation like `$a -$b`.
    Unary(Span, bool, &'static str, Span),
    /// A function with a vendor prefix will lose its own syntax: what that is,
    /// what will happen to its argument, and the text to put in quotes.
    Prefixed(&'static str, &'static str, Tpl),
}

pub const WITH: u32 = 5;

/// `@use` or `@forward`.
#[derive(Clone, Copy)]
pub struct Use {
    pub url: u32,
    /// Namespace, `NONE` for `as *`. For `@forward`, the prefix or `NONE`.
    pub name: u32,
    /// `WITH` numbers for each variable in `extra`: the variable, the
    /// expression, whether it is a default, and the span.
    pub with: u32,
    pub with_len: u32,
    /// `show`/`hide` names in `extra`; variables have `VARIABLE` set.
    pub names: u32,
    pub names_len: u32,
    pub show: bool,
    pub hide: bool,
}

pub struct Ast {
    pub exprs: Vec<Expr>,
    /// Where each expression is, for messages and source maps. Nothing else
    /// reads this or the other columns of spans.
    pub expr_spans: Vec<Span>,
    /// Expressions in parentheses, which have no node, with where those are.
    /// Ordered by expression, inner parentheses first.
    pub in_parens: Vec<(u32, Span)>,
    /// `+` and `-` in calculations without whitespace on both sides.
    pub tight: Vec<u32>,
    /// Whether a stylesheet defines a function with the name of one.
    pub own_calculation: bool,
    pub lits: Vec<V>,
    pub extra: Vec<u32>,
    pub stmts: Vec<Stmt>,
    pub stmt_spans: Vec<Span>,
    pub calls: Vec<Call>,
    pub ns_refs: Vec<NsRef>,
    pub lists: Vec<ListExpr>,
    pub params: Vec<Param>,
    pub callables: Vec<Callable>,
    pub eaches: Vec<Each>,
    pub fors: Vec<For>,
    pub maybes: Vec<SetMaybe>,
    pub sights: Vec<Sight>,
    pub set_sights: Vec<SetSight>,
    /// The local variables in sight of a call that may ask for them by name:
    /// the call and a run of (name, index into `sights`) in `extra`.
    pub in_sight: Vec<(u32, u32, u32)>,
    /// The same for functions, and for mixins with `MIXIN` set in the name. The
    /// indexes are into `chains`.
    pub callables_in_sight: Vec<(u32, u32, u32)>,
    pub chains: Vec<Chain>,
    /// Calls that may ask for `@content` and stand in a mixin.
    pub in_mixin: Vec<u32>,
    pub comments: Vec<Comment>,
    pub decls: Vec<Decl>,
    pub at_rules: Vec<AtRule>,
    pub uses: Vec<Use>,
    pub inlines: Vec<Inline>,
}

impl Ast {
    /// Room for a large project, so the columns rarely move as they grow.
    pub fn new() -> Self {
        Ast {
            exprs: Vec::with_capacity(1 << 16),
            expr_spans: Vec::with_capacity(1 << 16),
            in_parens: Vec::with_capacity(1 << 10),
            tight: Vec::new(),
            own_calculation: false,
            lits: Vec::with_capacity(1 << 15),
            extra: Vec::with_capacity(1 << 16),
            stmts: Vec::with_capacity(1 << 15),
            stmt_spans: Vec::with_capacity(1 << 15),
            calls: Vec::with_capacity(1 << 13),
            ns_refs: Vec::new(),
            lists: Vec::with_capacity(1 << 12),
            params: Vec::with_capacity(1 << 10),
            callables: Vec::with_capacity(1 << 10),
            eaches: Vec::with_capacity(256),
            fors: Vec::new(),
            maybes: Vec::with_capacity(256),
            sights: Vec::new(),
            set_sights: Vec::new(),
            in_sight: Vec::new(),
            callables_in_sight: Vec::new(),
            in_mixin: Vec::new(),
            chains: Vec::new(),
            comments: Vec::with_capacity(256),
            decls: Vec::with_capacity(1 << 13),
            at_rules: Vec::new(),
            uses: Vec::new(),
            inlines: Vec::new(),
        }
    }

    pub fn is_in_parens(&self, e: u32) -> bool {
        self.in_parens.binary_search_by_key(&e, |p| p.0).is_ok()
    }

    /// Where an expression is, with any parentheses around it.
    pub fn outer_span(&self, e: u32) -> Span {
        let after = self.in_parens.partition_point(|p| p.0 <= e);
        match self.in_parens[..after].last() {
            Some(&(of, span)) if of == e => span,
            _ => self.expr_spans[e as usize],
        }
    }

    /// Whether an expression starts with a `+` that belongs to no number.
    pub fn starts_with_plus(&self, mut e: u32) -> bool {
        loop {
            match self.exprs[e as usize] {
                Expr::Bin(_, a, _) | Expr::Div(a, _) | Expr::Slash(a, _) => e = a,
                Expr::Pos(_) => return true,
                _ => return false,
            }
        }
    }

    /// The parts of a template.
    pub fn parts(&self, t: Tpl) -> &[u32] {
        &self.extra[t.start as usize..(t.start + t.len) as usize]
    }
}

use std::{iter::Iterator, mem::ManuallyDrop};

use bumpalo::Bump;
use codemap::{Span, Spanned};

use crate::{
    arena::AstArena,
    color::{Color, ColorFormat},
    common::{BinaryOp, Brackets, Identifier, ListSeparator, QuoteKind, UnaryOp},
    unit::Unit,
    value::{CalculationName, Number},
};

use super::{
    ArgumentInvocation, AstSupportsCondition, Interpolation, InterpolationBuilder,
    InterpolationPart,
};

/// Represented by the legacy `if($condition, $if-true, $if-false)` function
#[derive(Debug, Clone)]
pub struct Ternary<'a>(pub ArgumentInvocation<'a>);

/// An atom in a CSS-native `if()` condition
#[derive(Debug, Clone)]
pub enum IfConditionAtom<'a> {
    /// `sass(expr)` — evaluable at compile time
    Sass(AstExpr<'a>, Span),
    /// `css(...)`, `var(...)`, `attr(...)`, or any other CSS function — raw passthrough
    /// Contains an Interpolation for the full text (including function name and parens)
    Css(Interpolation<'a>, Span),
    /// Like Css but formed from adjacent raw substitutions (var, attr, if, interp).
    /// Cannot coexist with sass() in the same condition.
    CssRaw(Interpolation<'a>, Span),
    /// `#{...}` interpolation — evaluated then treated as raw CSS
    Interp(AstExpr<'a>, Span),
}

/// A boolean condition in a CSS-native `if()` expression
#[derive(Debug, Clone)]
pub enum IfCondition<'a> {
    Atom(IfConditionAtom<'a>),
    Not(&'a IfCondition<'a>, Span),
    And(&'a [IfCondition<'a>]),
    Or(&'a [IfCondition<'a>]),
    Paren(&'a IfCondition<'a>),
    /// The `else` keyword — always true
    Else,
}

/// A single clause in a CSS-native `if()`: `condition: value`
#[derive(Debug, Clone)]
pub struct IfClause<'a> {
    pub condition: IfCondition<'a>,
    pub value: AstExpr<'a>,
}

/// CSS-native `if()` expression with condition clauses
#[derive(Debug, Clone)]
pub struct CssIfExpression<'a> {
    pub clauses: &'a [IfClause<'a>],
    pub span: Span,
}

#[derive(Debug, Clone, Copy)]
pub struct ListExpr<'a> {
    pub elems: &'a [Spanned<AstExpr<'a>>],
    pub separator: ListSeparator,
    pub brackets: Brackets,
}

#[derive(Debug, Clone)]
pub struct FunctionCallExpr<'a> {
    pub namespace: Option<Spanned<Identifier>>,
    pub name: Identifier,
    /// Original function name before underscore→dash normalization.
    /// Used for plain CSS function output to preserve the original casing/underscores.
    pub original_name: &'a str,
    pub arguments: &'a ArgumentInvocation<'a>,
    pub span: Span,
    /// True if the function name was written with literal `--` prefix (CSS custom function).
    /// False if it was written with `__` (Sass function that normalizes to `--`).
    pub is_css_custom_function: bool,
}

#[derive(Debug, Clone)]
pub struct InterpolatedFunction<'a> {
    pub name: Interpolation<'a>,
    pub arguments: ArgumentInvocation<'a>,
    pub span: Span,
}

/// A call to a CSS math function name (e.g. `min`, `sqrt`, `round`) that dart-sass
/// treats as shadowable: a user-defined or module function of the same name takes
/// precedence over the calculation at evaluation time (scope isn't known at parse
/// time). Carries both parses of the same argument text so the evaluator can pick
/// one without reparsing. `calc` and `clamp` use this as well, since
/// user-defined functions with those names shadow the calculation syntax.
#[derive(Debug, Clone)]
pub struct CalculationWithFallbackExpr<'a> {
    /// Lowercased function name, used to look up a possible override in scope.
    pub name: Identifier,
    /// The calculation node, evaluated when no override is found.
    pub calculation: AstExpr<'a>,
    /// The original calculation parse error, if the calculation syntax was
    /// invalid. A user-defined function still shadows this error.
    pub calculation_error: Option<(&'a str, Span)>,
    /// The same call parsed as an ordinary function invocation, used when an
    /// override is found.
    pub invocation: &'a ArgumentInvocation<'a>,
    pub span: Span,
}

/// The unit of a number literal.
///
/// A literal's unit is always a single unit, never [`Unit::Complex`], so it
/// owns no heap data. `Unit` as a type can own an `Arc`, though, which would
/// make every `AstExpr` need dropping and keep it out of the drop-free arena
/// (#9). `ManuallyDrop` records the invariant for the type system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteralUnit(ManuallyDrop<Unit>);

impl LiteralUnit {
    pub const NONE: Self = Self(ManuallyDrop::new(Unit::None));

    /// Wraps a single unit. Returns `None` for [`Unit::Complex`], whose
    /// `Arc` the `ManuallyDrop` would otherwise leak.
    pub fn new(unit: Unit) -> Option<Self> {
        match unit {
            Unit::Complex(_) => None,
            unit => Some(Self(ManuallyDrop::new(unit))),
        }
    }

    pub fn unit(&self) -> &Unit {
        &self.0
    }
}

/// A hex or named color literal (`#abc`, `red`).
///
/// Stored as plain channels plus the source text rather than an
/// `Rc<Color>`: the arena never runs destructors, so an `Rc` here leaked its
/// allocation on every compile (#9). The evaluator builds the runtime
/// [`Color`] from it on demand.
#[derive(Debug, Clone, Copy)]
pub struct AstColor<'a> {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
    /// The literal source text to serialize the color as, or `None` to infer
    /// a format (hex colors with alpha are not emitted as hex).
    pub literal: Option<&'a str>,
}

impl AstColor<'_> {
    pub(crate) fn to_color(self) -> Color {
        Color::new_rgba(
            Number(self.red),
            Number(self.green),
            Number(self.blue),
            Number(self.alpha),
            match self.literal {
                Some(text) => ColorFormat::Literal(text.to_owned()),
                None => ColorFormat::Infer,
            },
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AstSassMap<'a>(pub &'a [(Spanned<AstExpr<'a>>, AstExpr<'a>)]);

#[derive(Debug, Clone)]
pub struct BinaryOpExpr<'a> {
    pub lhs: AstExpr<'a>,
    pub op: BinaryOp,
    pub rhs: AstExpr<'a>,
    pub allows_slash: bool,
    pub span: Span,
}

/// Arena-boxed to keep `AstExpr` within its size guard — `args: Vec<Self>` made
/// this the largest inline variant even before a span field was needed.
#[derive(Debug, Clone)]
pub struct CalculationExpr<'a> {
    pub name: CalculationName,
    pub args: &'a [AstExpr<'a>],
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum AstExpr<'a> {
    BinaryOp(&'a BinaryOpExpr<'a>),
    True,
    False,
    Calculation(&'a CalculationExpr<'a>),
    CalculationWithFallback(&'a CalculationWithFallbackExpr<'a>),
    Color(&'a AstColor<'a>),
    CssIf(&'a CssIfExpression<'a>),
    FunctionCall(&'a FunctionCallExpr<'a>),
    If(&'a Ternary<'a>),
    InterpolatedFunction(&'a InterpolatedFunction<'a>),
    List(ListExpr<'a>),
    Map(AstSassMap<'a>),
    Null,
    Number {
        n: Number,
        unit: LiteralUnit,
    },
    Paren(&'a AstExpr<'a>),
    ParentSelector,
    String(StringExpr<'a>, Span),
    Supports(&'a AstSupportsCondition<'a>),
    UnaryOp(UnaryOp, &'a AstExpr<'a>, Span),
    Variable {
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
    },
}

// todo: make quotes bool
// todo: track span inside
#[derive(Debug, Clone)]
pub struct StringExpr<'a>(pub Interpolation<'a>, pub QuoteKind);

impl<'a> StringExpr<'a> {
    fn quote_inner_text(
        text: &str,
        quote: char,
        buffer: &mut InterpolationBuilder<'a>,
        // default=false
        is_static: bool,
    ) {
        let mut chars = text.chars().peekable();
        while let Some(char) = chars.next() {
            if char == '\n' || char == '\r' {
                buffer.add_char('\\');
                buffer.add_char('a');
                if let Some(next) = chars.peek() {
                    if next.is_ascii_whitespace() || next.is_ascii_hexdigit() {
                        buffer.add_char(' ');
                    }
                }
            } else {
                if char == quote
                    || char == '\\'
                    || (is_static && char == '#' && chars.peek() == Some(&'{'))
                {
                    buffer.add_char('\\');
                }
                buffer.add_char(char);
            }
        }
    }

    fn best_quote<'b>(strings: impl Iterator<Item = &'b str>, preferred: Option<char>) -> char {
        let mut contains_double_quote = false;
        for s in strings {
            for c in s.chars() {
                if c == '\'' {
                    return '"';
                }
                if c == '"' {
                    contains_double_quote = true;
                }
            }
        }
        if contains_double_quote {
            '\''
        } else {
            preferred.unwrap_or('"')
        }
    }

    pub fn as_interpolation(
        self,
        is_static: bool,
        preferred_quote: Option<char>,
        arena: &'a Bump,
    ) -> Interpolation<'a> {
        if self.1 == QuoteKind::None {
            return self.0;
        }

        let quote = Self::best_quote(
            self.0.contents.iter().filter_map(|c| match c {
                InterpolationPart::Expr(..) => None,
                InterpolationPart::String(text) => Some(*text),
            }),
            preferred_quote,
        );

        let mut buffer = InterpolationBuilder::new();
        buffer.add_char(quote);

        for value in self.0 {
            match value {
                InterpolationPart::Expr(e) => buffer.add_expr(e.clone()),
                InterpolationPart::String(text) => {
                    Self::quote_inner_text(text, quote, &mut buffer, is_static);
                }
            }
        }

        buffer.add_char(quote);

        buffer.finish(arena)
    }
}

impl<'a> AstExpr<'a> {
    pub fn is_variable(&self) -> bool {
        matches!(self, Self::Variable { .. })
    }

    pub fn is_slash_operand(&self) -> bool {
        match self {
            Self::Number { .. } => true,
            Self::Calculation(calc) => calc.name == CalculationName::Calc,
            Self::CalculationWithFallback(calc) => calc.name.with_str(|s| s == "calc"),
            Self::BinaryOp(binop) => binop.allows_slash,
            _ => false,
        }
    }

    pub fn slash(left: Self, right: Self, span: Span, arena: &'a bumpalo::Bump) -> Self {
        Self::BinaryOp(arena.alloc_node(BinaryOpExpr {
            lhs: left,
            op: BinaryOp::Div,
            rhs: right,
            allows_slash: true,
            span,
        }))
    }

    pub const fn span(self, span: Span) -> Spanned<Self> {
        Spanned { node: self, span }
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;
    use std::mem::size_of;

    /// Verify AstExpr stays <= 40 bytes. FunctionCall was arena-allocated (Plan
    /// 024), matching every other multi-field variant, dropping the enum from
    /// 64 to 40 bytes. If this fails, a new large variant was added without
    /// boxing/arena-refing it — check which variant grew and box it.
    #[test]
    fn ast_expr_size() {
        assert!(
            size_of::<AstExpr>() <= 40,
            "AstExpr grew to {} bytes",
            size_of::<AstExpr>()
        );
    }
}

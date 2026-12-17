use std::{iter::Iterator, mem};

use codemap::{Span, Spanned};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    common::{Identifier, ListSeparator, NamedArgsView, SmallOrderedMap},
    error::SassResult,
    utils::to_sentence,
    value::Value,
};

use super::AstExpr;

#[derive(Debug, Clone)]
pub struct Argument<'a> {
    pub name: Identifier,
    pub default: Option<AstExpr<'a>>,
    /// Span of `default`, recorded only when source maps are enabled (dart
    /// maps a parameter bound to its default at the default expression).
    pub default_span: Option<Span>,
}

impl Argument<'static> {
    pub(crate) fn required(name: &str) -> Self {
        Self {
            name: Identifier::from(name),
            default: None,
            default_span: None,
        }
    }
}

/// Report every unknown keyword in call-site order, as in Dart Sass.
pub(crate) fn check_unknown_parameters<'a>(
    names: impl Iterator<Item = &'a Identifier>,
    span: Span,
) -> SassResult<()> {
    let names: Vec<_> = names.map(|name| format!("${name}")).collect();
    let noun = match names.len() {
        0 => return Ok(()),
        1 => "parameter",
        _ => "parameters",
    };
    Err((
        format!("No {noun} named {}.", to_sentence(names, "or")),
        span,
    )
        .into())
}

#[derive(Debug, Clone)]
pub struct ArgumentDeclaration<'a> {
    pub args: &'a [Argument<'a>],
    pub rest: Option<Identifier>,
}

impl<'a> ArgumentDeclaration<'a> {
    pub fn empty() -> Self {
        Self {
            args: &[],
            rest: None,
        }
    }

    /// How many variables binding a call's arguments puts in the callee's
    /// scope: one per parameter, plus the rest argument list.
    pub(crate) fn binding_count(&self) -> usize {
        self.args.len() + usize::from(self.rest.is_some())
    }

    pub fn verify<T, N: NamedArgsView<Identifier, T> + ?Sized>(
        &self,
        num_positional: usize,
        names: &N,
        span: Span,
    ) -> SassResult<()> {
        let mut named_used = 0;

        for i in 0..self.args.len() {
            let argument = &self.args[i];

            if i < num_positional {
                if names.contains_key(&argument.name) {
                    // todo: _originalArgumentName
                    return Err((
                        format!(
                            "Argument ${} was passed both by position and by name.",
                            argument.name
                        ),
                        span,
                    )
                        .into());
                }
            } else if names.contains_key(&argument.name) {
                named_used += 1;
            } else if argument.default.is_none() {
                // todo: _originalArgumentName
                return Err((format!("Missing argument ${}.", argument.name), span).into());
            }
        }

        if self.rest.is_some() {
            return Ok(());
        }

        if num_positional > self.args.len() {
            return Err((
                format!(
                    "Only {} {}{} allowed, but {num_positional} {} passed.",
                    self.args.len(),
                    if names.is_empty() { "" } else { "positional " },
                    if self.args.len() == 1 {
                        "argument"
                    } else {
                        "arguments"
                    },
                    if num_positional == 1 { "was" } else { "were" },
                    num_positional = num_positional,
                ),
                span,
            )
                .into());
        }

        if named_used < names.len() {
            let unknown = names
                .keys()
                .filter(|&name| !self.args.iter().any(|arg| &arg.name == name));
            return check_unknown_parameters(unknown, span);
        }

        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ArgumentInvocation<'a> {
    pub(crate) positional: &'a [AstExpr<'a>],
    pub(crate) named: &'a [(Identifier, AstExpr<'a>)],
    pub(crate) rest: Option<AstExpr<'a>>,
    pub(crate) keyword_rest: Option<AstExpr<'a>>,
    pub(crate) span: Span,
    /// Spans of the `positional`/`named` argument expressions, recorded only
    /// when source maps are enabled; empty slices otherwise (and on
    /// plain-CSS invocations, which never bind Sass variables). When
    /// non-empty they are parallel to `positional`/`named`.
    pub(crate) positional_spans: &'a [Span],
    pub(crate) named_spans: &'a [Span],
    pub(crate) rest_span: Option<Span>,
    pub(crate) keyword_rest_span: Option<Span>,
}

impl<'a> ArgumentInvocation<'a> {
    pub fn empty(span: Span) -> Self {
        Self {
            positional: &[],
            named: &[],
            rest: None,
            keyword_rest: None,
            span,
            positional_spans: &[],
            named_spans: &[],
            rest_span: None,
            keyword_rest_span: None,
        }
    }
}

// todo: hack for builtin `call`
//
// Two lifetimes: `'b` is how long *this borrow* of the invocation is held
// (may be short-lived, e.g. a reference into an owned `AstInclude` field),
// while `'a` is the arena/AST content lifetime (always 'static in practice).
// Keeping them separate lets callers pass either a genuinely `'static`
// reference (e.g. `FunctionCallExpr::arguments`, which is itself an arena
// reference) or a shorter-lived one (e.g. `&include_stmt.args`) without
// forcing the latter to prove it's `'static`.
#[derive(Debug, Clone)]
pub(crate) enum MaybeEvaledArguments<'b, 'a> {
    Invocation(&'b ArgumentInvocation<'a>),
    Evaled(ArgumentResult),
}

/// Provenance spans for evaluated arguments — grass's equivalent of
/// dart-sass's `_ArgumentResults.positionalNodes`/`namedNodes` plus the
/// `nodeWithSpan` the callable was invoked with. Only constructed when
/// source maps are enabled. Ordinary builtin functions skip these spans
/// for fresh invocations. User callables, custom callbacks, builtin mixins
/// and arguments forwarded through `call()` retain provenance.
#[derive(Debug, Clone)]
pub(crate) struct ArgumentSpans {
    /// Parallel to `ArgumentResult::positional` (`None` entries mean "no
    /// span known"; the binder falls back to `callable_node`).
    pub positional: Vec<Option<Span>>,
    pub named: FxHashMap<Identifier, Span>,
    /// Span of the node the callable was invoked from (`@include` rule,
    /// function-call expression, or `@content` rule) — dart binds the rest
    /// arglist and any argument without its own node to this span.
    pub callable_node: Span,
}

/// Positional indices already consumed through [`ArgumentResult::get_positional`].
///
/// Consuming a positional argument leaves a [`Value::Null`] gravestone, which
/// is indistinguishable from a genuine Sass `null`, so
/// [`ArgumentResult::get_variadic`] consults this to skip consumed slots only.
/// Builtins nearly always read a few leading positions, so indices below 64
/// live in a bitmask and only larger ones spill into an allocated set.
#[derive(Debug, Clone, Default)]
pub(crate) struct ConsumedPositions {
    low: u64,
    overflow: Option<Box<FxHashSet<usize>>>,
}

impl ConsumedPositions {
    #[inline]
    fn insert(&mut self, idx: usize) {
        if idx < 64 {
            self.low |= 1 << idx;
        } else {
            self.overflow.get_or_insert_with(Box::default).insert(idx);
        }
    }

    #[inline]
    fn contains(&self, idx: usize) -> bool {
        if idx < 64 {
            self.low & (1 << idx) != 0
        } else {
            self.overflow.as_ref().is_some_and(|set| set.contains(&idx))
        }
    }
}

/// Function arguments that have been evaluated
///
/// Arguments may be passed either positionally or by name. Positional arguments
/// may not come after named ones.
#[derive(Debug, Clone)]
pub struct ArgumentResult {
    pub(crate) positional: Vec<Value>,
    pub(crate) named: SmallOrderedMap<Identifier, Value>,
    pub(crate) separator: ListSeparator,
    pub(crate) span: Span,
    pub(crate) touched: ConsumedPositions,
    /// `None` unless source maps are enabled (see [`ArgumentSpans`]).
    pub(crate) spans: Option<Box<ArgumentSpans>>,
}

impl ArgumentResult {
    /// Get argument by name
    ///
    /// Removes the argument
    pub fn get_named<T: Into<Identifier>>(&mut self, val: T) -> Option<Spanned<Value>> {
        // Most calls pass no named arguments; skip converting (and interning)
        // the parameter name when there is nothing to look it up in.
        if self.named.is_empty() {
            return None;
        }
        self.named.shift_remove(&val.into()).map(|n| Spanned {
            node: n,
            span: self.span,
        })
    }

    /// Get a positional argument by 0-indexed position
    ///
    /// Replaces argument with [`Value::Null`] gravestone
    pub fn get_positional(&mut self, idx: usize) -> Option<Spanned<Value>> {
        let val = match self.positional.get_mut(idx) {
            Some(v) => Some(Spanned {
                node: mem::replace(v, Value::Null),
                span: self.span,
            }),
            None => None,
        };

        self.touched.insert(idx);
        val
    }

    /// Get an argument by either name or position
    ///
    /// If the named argument does not exist, then the position is checked. Like
    /// [`ArgumentResult::get_named`] and [`ArgumentResult::get_positional`], this
    /// function removes the argument or replaces it with a gravestone
    pub fn get<T: Into<Identifier>>(&mut self, position: usize, name: T) -> Option<Spanned<Value>> {
        match self.get_named(name) {
            Some(v) => Some(v),
            None => self.get_positional(position),
        }
    }

    /// Like [`ArgumentResult::get`], but returns a result if the argument doesn't exist
    pub fn get_err(&mut self, position: usize, name: &str) -> SassResult<Value> {
        match self.get_named(name) {
            Some(v) => Ok(v.node),
            None => match self.get_positional(position) {
                Some(v) => Ok(v.node),
                None => Err((format!("Missing argument ${name}."), self.span()).into()),
            },
        }
    }

    pub const fn span(&self) -> Span {
        self.span
    }

    pub(crate) fn len(&self) -> usize {
        self.positional.len() + self.named.len()
    }

    /// Assert that this function has at least `min` number of args
    pub(crate) fn min_args(&self, min: usize) -> SassResult<()> {
        let len = self.len();
        if len < min {
            let phrase = match min {
                1 => "one argument",
                2 => "two arguments",
                3 => "three arguments",
                _ => todo!("min args greater than three"),
            };

            return Err((format!("At least {phrase} must be passed."), self.span()).into());
        }
        Ok(())
    }

    /// Assert that this function has at most `max` number of args
    pub fn max_args(&self, max: usize) -> SassResult<()> {
        let len = self.len();
        if len > max {
            let mut err = String::with_capacity(50);
            #[allow(unknown_lints, clippy::format_push_string)]
            err.push_str(&format!("Only {max} argument"));
            if max != 1 {
                err.push('s');
            }
            err.push_str(" allowed, but ");
            err.push_str(&len.to_string());
            err.push(' ');
            if len == 1 {
                err.push_str("was passed.");
            } else {
                err.push_str("were passed.");
            }
            return Err((err, self.span()).into());
        }
        Ok(())
    }

    /// Get an argument by name or position. If the argument does not exist, use
    /// the default value provided
    pub fn default_arg(&mut self, position: usize, name: &'static str, default: Value) -> Value {
        match self.get(position, name) {
            Some(val) => val.node,
            None => default,
        }
    }

    pub(crate) fn remove_positional(&mut self, position: usize) -> Option<Value> {
        if self.positional.len() > position {
            if let Some(spans) = &mut self.spans {
                if spans.positional.len() > position {
                    spans.positional.remove(position);
                }
            }
            Some(self.positional.remove(position))
        } else {
            None
        }
    }

    /// Forwarding through `meta.apply`/`call()` loses per-argument nodes in
    /// dart-sass — bound arguments map to the invocation itself (verified vs
    /// sass 1.101.0). Drop the per-arg spans and keep only `callable_node`.
    pub(crate) fn degrade_spans_to_callable_node(&mut self) {
        if let Some(spans) = &mut self.spans {
            spans.positional.clear();
            spans.named.clear();
        }
    }

    /// Check a fixed builtin signature before consuming any arguments.
    pub(crate) fn verify(&self, parameters: &[Argument]) -> SassResult<()> {
        ArgumentDeclaration {
            args: parameters,
            rest: None,
        }
        .verify(self.positional.len(), &self.named, self.span)
    }

    /// Error if any named arguments remain unconsumed.
    pub(crate) fn no_remaining_named(&self) -> SassResult<()> {
        if self.named.is_empty() {
            return Ok(());
        }
        check_unknown_parameters(self.named.keys(), self.span)
    }

    pub(crate) fn get_variadic(self) -> SassResult<Vec<Spanned<Value>>> {
        self.no_remaining_named()?;

        let Self {
            positional,
            span,
            touched,
            ..
        } = self;

        let args = positional
            .into_iter()
            .enumerate()
            .filter(|(idx, _)| !touched.contains(*idx))
            .map(|(_, node)| Spanned { node, span })
            .collect();

        Ok(args)
    }
}

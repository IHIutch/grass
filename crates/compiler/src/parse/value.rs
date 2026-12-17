use std::{iter::Iterator, marker::PhantomData};

use codemap::{Span, Spanned};

use crate::{
    arena::AstArena,
    ast::*,
    color::NAMED_COLORS,
    common::{unvendor, BinaryOp, Brackets, Identifier, ListSeparator, QuoteKind, UnaryOp},
    deprecation::Deprecation,
    error::SassResult,
    unit::Unit,
    utils::{as_hex, opposite_bracket},
    value::{CalculationName, Number},
    ContextFlags, Token,
};

use super::StylesheetParser;

pub(crate) type Predicate<'c, P> = &'c dyn Fn(&mut P) -> SassResult<bool>;

/// Splits `s` on commas that appear at nesting depth 0 (tracking
/// `(`/`[`/`{` so a comma inside a nested call, list, or map, or a quoted
/// string, isn't treated as a separator). Used to recover per-argument
/// source text for the `if-function` deprecation's message, since
/// `ArgumentInvocation` only keeps a span for the whole call.
///
/// Returns `None` if the result doesn't have exactly `expected` parts.
fn split_top_level_commas(s: &str, expected: usize) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut in_string: Option<char> = None;
    let mut chars = s.char_indices();

    while let Some((i, c)) = chars.next() {
        if let Some(quote) = in_string {
            if c == '\\' {
                chars.next();
            } else if c == quote {
                in_string = None;
            }
            continue;
        }

        match c {
            '"' | '\'' => in_string = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }

    parts.push(&s[start..]);

    if parts.len() == expected {
        Some(parts)
    } else {
        None
    }
}

/// Inserts a leading `0` before any bare decimal (`.5` -> `0.5`, `-.5` ->
/// `-0.5`) not already preceded by a digit. dart-sass's `if-function`
/// deprecation message reconstructs numeric literals via `SassNumber`'s
/// canonical (always-leading-zero) formatting rather than raw source text,
/// so this closes that one specific, common gap between grass's
/// source-text-based reconstruction and dart's AST-based one. Other, rarer
/// dart normalizations (e.g. single- to double-quote strings) aren't
/// replicated here.
fn add_leading_zero_to_bare_decimals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev: Option<char> = None;

    for (i, c) in s.char_indices() {
        if c == '.'
            && !prev.is_some_and(|p| p.is_ascii_digit())
            && s[i + 1..].starts_with(|n: char| n.is_ascii_digit())
        {
            out.push('0');
        }
        out.push(c);
        prev = Some(c);
    }

    out
}

fn is_hex_color<'a>(interpolation: &InterpolationBuilder<'a>) -> bool {
    if let Some(plain) = interpolation.as_plain() {
        if ![3, 4, 6, 8].contains(&plain.len()) {
            return false;
        }

        return plain.chars().all(|c| c.is_ascii_hexdigit());
    }

    false
}

pub(crate) struct ValueParser<'a, 'c, P: StylesheetParser<'a>> {
    comma_expressions: Option<Vec<Spanned<AstExpr<'a>>>>,
    space_expressions: Option<Vec<Spanned<AstExpr<'a>>>>,
    binary_operators: Option<Vec<BinaryOp>>,
    operands: Option<Vec<Spanned<AstExpr<'a>>>>,
    allow_slash: bool,
    single_expression: Option<Spanned<AstExpr<'a>>>,
    start: usize,
    inside_bracketed_list: bool,
    single_equals: bool,
    parse_until: Option<Predicate<'c, P>>,
    was_consuming_newlines: bool,
    _a: PhantomData<&'a ()>,
    /// Lexer buffer-index bounds `(start, end)` of the current
    /// `single_expression`, used to reconstruct the source text of an
    /// operand for the `strict-unary` deprecation message (dart-sass's
    /// `Deprecation.strictUnary`) without needing a `CodeMap` at parse time.
    single_expr_bounds: (usize, usize),
    /// Bounds of each operand in `operands`, parallel to that stack.
    operand_bounds: Option<Vec<(usize, usize)>>,
    /// Parallel to `binary_operators`: whether this `+`/`-` occurrence is a
    /// `strict-unary` candidate (preceded by whitespace, glued to its
    /// right-hand operand).
    ambiguous_unary: Option<Vec<bool>>,
}

impl<'a, 'c, P: StylesheetParser<'a>> ValueParser<'a, 'c, P> {
    pub fn parse_expression(
        parser: &mut P,
        parse_until: Option<Predicate<'c, P>>,
        inside_bracketed_list: bool,
        single_equals: bool,
    ) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        let mut value_parser = Self::new(parser, parse_until, inside_bracketed_list, single_equals);

        if value_parser.inside_bracketed_list {
            let bracket_start = parser.toks().cursor();

            parser.expect_char('[')?;
            parser.set_consume_newlines(true);
            parser.whitespace()?;

            if parser.scan_char(']') {
                parser.set_consume_newlines(value_parser.was_consuming_newlines);
                return Ok(AstExpr::List(ListExpr {
                    elems: &[],
                    separator: ListSeparator::Undecided,
                    brackets: Brackets::Bracketed,
                })
                .span(parser.toks_mut().span_from(bracket_start)));
            }
        };

        let mut value = value_parser.parse_expression_body(parser)?;
        value.span = parser.toks().span_from(start);
        Ok(value)
    }

    /// Parse an expression used as interpolation, including implicit
    /// interpolation in @at-root and @media queries.
    pub fn parse_interpolation_expression(
        parser: &mut P,
        parse_until: Option<Predicate<'c, P>>,
    ) -> SassResult<Spanned<AstExpr<'a>>> {
        let mut value_parser = Self::new(parser, parse_until, false, false);
        let mut value = value_parser.parse_expression_body(parser)?;
        // Parsing consumes trailing comments. Keep them out of the source
        // copied into warning suggestions, even after a binary expression.
        let end = value_parser.single_expr_bounds.1;
        value.span = parser.toks().span_range(value_parser.start, end);
        Ok(value)
    }

    fn parse_expression_body(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        if let Some(parse_until) = self.parse_until {
            if parse_until(parser)? {
                return Err(("Expected expression.", parser.toks().current_span()).into());
            }
        }
        self.start = parser.toks().cursor();
        self.single_expression = Some(self.parse_single_expression(parser)?);
        self.single_expr_bounds = (self.start, parser.toks().cursor());
        self.parse_value(parser)
    }

    pub fn new(
        parser: &mut P,
        parse_until: Option<Predicate<'c, P>>,
        inside_bracketed_list: bool,
        single_equals: bool,
    ) -> Self {
        Self {
            comma_expressions: None,
            space_expressions: None,
            binary_operators: None,
            operands: None,
            allow_slash: true,
            start: parser.toks().cursor(),
            single_expression: None,
            parse_until,
            inside_bracketed_list,
            single_equals,
            was_consuming_newlines: parser.is_consuming_newlines(),
            _a: PhantomData,
            single_expr_bounds: (0, 0),
            operand_bounds: None,
            ambiguous_unary: None,
        }
    }

    /// Parse a value from a stream of tokens
    ///
    /// This function will cease parsing if the predicate returns true.
    pub(crate) fn parse_value(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        parser.whitespace()?;

        let start = parser.toks().cursor();

        let was_in_parens = parser.flags().in_parens();

        loop {
            parser.whitespace()?;

            if let Some(parse_until) = self.parse_until {
                if parse_until(parser)? {
                    break;
                }
            }

            let first = parser.toks().peek();
            let iter_start = parser.toks().cursor();

            match first {
                Some(Token { kind: '(', .. }) => {
                    let expr = self.parse_paren_expr(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '[', .. }) => {
                    let expr = parser.parse_expression(None, Some(true), None)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '$', .. }) => {
                    let expr = Self::parse_variable(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '&', .. }) => {
                    let expr = Self::parse_selector(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '"', .. }) | Some(Token { kind: '\'', .. }) => {
                    let expr = parser
                        .parse_interpolated_string()?
                        .map_node(|s| AstExpr::String(s, parser.toks_mut().span_from(start)));
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '#', .. }) => {
                    let expr = self.parse_hash(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '=', .. }) => {
                    parser.toks_mut().next();
                    if self.single_equals
                        && !matches!(parser.toks().peek(), Some(Token { kind: '=', .. }))
                    {
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::SingleEq,
                                span: parser.toks_mut().span_from(start),
                            },
                            false,
                            parser,
                        )?;
                    } else {
                        parser.expect_char('=')?;
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::Equal,
                                span: parser.toks_mut().span_from(start),
                            },
                            false,
                            parser,
                        )?;
                    }
                }
                Some(Token { kind: '!', .. }) => match parser.toks().peek_n(1) {
                    Some(Token { kind: '=', .. }) => {
                        parser.toks_mut().next();
                        parser.toks_mut().next();
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::NotEqual,
                                span: parser.toks_mut().span_from(start),
                            },
                            false,
                            parser,
                        )?;
                    }
                    Some(Token { kind, .. })
                        if kind.is_ascii_whitespace() || kind == 'i' || kind == 'I' =>
                    {
                        let expr = Self::parse_important_expr(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    }
                    None => {
                        let expr = Self::parse_important_expr(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    }
                    Some(..) => break,
                },
                Some(Token { kind: '<', .. }) => {
                    parser.toks_mut().next();
                    self.add_operator(
                        Spanned {
                            node: if parser.scan_char('=') {
                                BinaryOp::LessThanEqual
                            } else {
                                BinaryOp::LessThan
                            },
                            span: parser.toks_mut().span_from(start),
                        },
                        false,
                        parser,
                    )?;
                }
                Some(Token { kind: '>', .. }) => {
                    parser.toks_mut().next();
                    self.add_operator(
                        Spanned {
                            node: if parser.scan_char('=') {
                                BinaryOp::GreaterThanEqual
                            } else {
                                BinaryOp::GreaterThan
                            },
                            span: parser.toks_mut().span_from(start),
                        },
                        false,
                        parser,
                    )?;
                }
                Some(Token { kind: '*', .. }) => {
                    parser.toks_mut().next();
                    self.add_operator(
                        Spanned {
                            node: BinaryOp::Mul,
                            span: parser.toks().current_span(),
                        },
                        false,
                        parser,
                    )?;
                }
                Some(Token { kind: '+', .. }) => {
                    if self.single_expression.is_none() {
                        let expr = self.parse_unary_operation(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    } else {
                        let space_before = matches!(
                            parser.toks_mut().peek_previous(),
                            Some(Token {
                                kind: ' ' | '\t' | '\n' | '\r',
                                ..
                            })
                        );
                        parser.toks_mut().next();
                        let space_after = matches!(
                            parser.toks().peek(),
                            Some(Token {
                                kind: ' ' | '\t' | '\n' | '\r',
                                ..
                            })
                        );
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::Plus,
                                span: parser.toks_mut().span_from(start),
                            },
                            space_before && !space_after,
                            parser,
                        )?;
                    }
                }
                Some(Token { kind: '-', .. }) => {
                    if matches!(
                        parser.toks().peek_n(1),
                        Some(Token {
                            kind: '0'..='9' | '.',
                            ..
                        })
                    ) && (self.single_expression.is_none()
                        || matches!(
                            parser.toks_mut().peek_previous(),
                            Some(Token {
                                kind: ' ' | '\t' | '\n' | '\r',
                                ..
                            })
                        ))
                    {
                        let expr = ValueParser::parse_number(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    } else if parser.looking_at_interpolated_identifier() {
                        let expr = self.parse_identifier_like(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    } else if self.single_expression.is_none() {
                        let expr = self.parse_unary_operation(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    } else {
                        let space_before = matches!(
                            parser.toks_mut().peek_previous(),
                            Some(Token {
                                kind: ' ' | '\t' | '\n' | '\r',
                                ..
                            })
                        );
                        parser.toks_mut().next();
                        let space_after = matches!(
                            parser.toks().peek(),
                            Some(Token {
                                kind: ' ' | '\t' | '\n' | '\r',
                                ..
                            })
                        );
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::Minus,
                                span: parser.toks_mut().span_from(start),
                            },
                            space_before && !space_after,
                            parser,
                        )?;
                    }
                }
                Some(Token { kind: '/', .. }) => {
                    if self.single_expression.is_none() {
                        let expr = self.parse_unary_operation(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    } else {
                        parser.toks_mut().next();
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::Div,
                                span: parser.toks_mut().span_from(start),
                            },
                            false,
                            parser,
                        )?;
                    }
                }
                Some(Token { kind: '%', .. }) => {
                    // Check if % is followed (past whitespace) by a valid
                    // expression start, indicating it's a binary mod operator.
                    // If not, treat it as a standalone CSS value.
                    let mut n = 1;
                    while matches!(
                        parser.toks().peek_n(n),
                        Some(Token {
                            kind: ' ' | '\t' | '\n' | '\r',
                            ..
                        })
                    ) {
                        n += 1;
                    }
                    let is_binary_op = match parser.toks().peek_n(n) {
                        Some(Token {
                            kind: '0'..='9' | '.' | '(' | '$' | '#' | '"' | '\'' | '-' | '+',
                            ..
                        }) => true,
                        Some(Token {
                            kind: 'a'..='z' | 'A'..='Z' | '_' | '\\',
                            ..
                        }) => true,
                        Some(Token { kind: c, .. }) if c > '\u{7f}' => true,
                        _ => false,
                    };

                    if is_binary_op {
                        parser.toks_mut().next();
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::Rem,
                                span: parser.toks().current_span(),
                            },
                            false,
                            parser,
                        )?;
                    } else {
                        let expr_start = parser.toks().cursor();
                        parser.toks_mut().next();
                        let span = parser.toks_mut().span_from(expr_start);
                        let expr = AstExpr::String(
                            StringExpr(
                                InterpolationBuilder::new_plain("%".to_owned())
                                    .finish(parser.arena()),
                                QuoteKind::None,
                            ),
                            span,
                        )
                        .span(span);
                        self.add_single_expression(expr, iter_start, parser)?;
                    }
                }
                Some(Token {
                    kind: '0'..='9', ..
                }) => {
                    let expr = ValueParser::parse_number(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: '.', .. }) => {
                    if matches!(parser.toks().peek_n(1), Some(Token { kind: '.', .. })) {
                        break;
                    }
                    let expr = ValueParser::parse_number(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: 'a', .. }) => {
                    if !parser.is_plain_css() && parser.scan_identifier("and", false)? {
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::And,
                                span: parser.toks_mut().span_from(start),
                            },
                            false,
                            parser,
                        )?;
                    } else {
                        let expr = self.parse_identifier_like(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    }
                }
                Some(Token { kind: 'o', .. }) => {
                    if !parser.is_plain_css() && parser.scan_identifier("or", false)? {
                        self.add_operator(
                            Spanned {
                                node: BinaryOp::Or,
                                span: parser.toks_mut().span_from(start),
                            },
                            false,
                            parser,
                        )?;
                    } else {
                        let expr = self.parse_identifier_like(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    }
                }
                Some(Token { kind: 'u', .. }) | Some(Token { kind: 'U', .. }) => {
                    if matches!(parser.toks().peek_n(1), Some(Token { kind: '+', .. })) {
                        let expr = Self::parse_unicode_range(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    } else {
                        let expr = self.parse_identifier_like(parser)?;
                        self.add_single_expression(expr, iter_start, parser)?;
                    }
                }
                Some(Token {
                    kind: 'b'..='z', ..
                })
                | Some(Token {
                    kind: 'A'..='Z', ..
                })
                | Some(Token { kind: '_', .. })
                | Some(Token { kind: '\\', .. })
                | Some(Token {
                    kind: '\u{80}'..=std::char::MAX,
                    ..
                }) => {
                    let expr = self.parse_identifier_like(parser)?;
                    self.add_single_expression(expr, iter_start, parser)?;
                }
                Some(Token { kind: ',', .. }) => {
                    // If we discover we're parsing a list whose first element is a
                    // division operation, and we're in parentheses, reparse outside of a
                    // paren context. This ensures that `(1/2, 1)` doesn't perform division
                    // on its first element.
                    if parser.flags().in_parens() {
                        parser.flags_mut().set(ContextFlags::IN_PARENS, false);
                        if self.allow_slash {
                            self.reset_state(parser)?;
                            continue;
                        }
                        // todo: does this branch ever get hit
                    }

                    if self.single_expression.is_none() {
                        return Err(("Expected expression.", parser.toks().current_span()).into());
                    }

                    self.resolve_space_expressions(parser)?;

                    // [resolveSpaceExpressions] can modify [singleExpression_], but it
                    // can't set it to null`.
                    self.comma_expressions
                        .get_or_insert_with(Default::default)
                        .push(self.single_expression.take().unwrap());
                    parser.toks_mut().next();
                    self.allow_slash = true;
                }
                Some(..) | None => break,
            }
        }

        if self.inside_bracketed_list {
            parser.expect_char(']')?;
            parser.set_consume_newlines(self.was_consuming_newlines);
        }

        if self.comma_expressions.is_some() {
            self.resolve_space_expressions(parser)?;

            parser
                .flags_mut()
                .set(ContextFlags::IN_PARENS, was_in_parens);

            if let Some(single_expression) = self.single_expression.take() {
                self.comma_expressions
                    .as_mut()
                    .unwrap()
                    .push(single_expression);
            }

            Ok(AstExpr::List(ListExpr {
                elems: parser
                    .arena()
                    .alloc_nodes(self.comma_expressions.take().unwrap()),
                separator: ListSeparator::Comma,
                brackets: if self.inside_bracketed_list {
                    Brackets::Bracketed
                } else {
                    Brackets::None
                },
            })
            .span(parser.toks_mut().span_from(start)))
        } else if self.inside_bracketed_list && self.space_expressions.is_some() {
            self.resolve_operations(parser)?;

            self.space_expressions
                .as_mut()
                .unwrap()
                .push(self.single_expression.take().unwrap());

            Ok(AstExpr::List(ListExpr {
                elems: parser
                    .arena()
                    .alloc_nodes(self.space_expressions.take().unwrap()),
                separator: ListSeparator::Space,
                brackets: Brackets::Bracketed,
            })
            .span(parser.toks_mut().span_from(start)))
        } else {
            self.resolve_space_expressions(parser)?;

            if self.inside_bracketed_list {
                return Ok(AstExpr::List(ListExpr {
                    elems: parser
                        .arena()
                        .alloc_nodes([self.single_expression.take().unwrap()]),
                    separator: ListSeparator::Undecided,
                    brackets: Brackets::Bracketed,
                })
                .span(parser.toks_mut().span_from(start)));
            }

            Ok(self.single_expression.take().unwrap())
        }
    }

    fn parse_single_expression(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        let first = parser.toks().peek();

        match first {
            Some(Token { kind: '(', .. }) => self.parse_paren_expr(parser),
            Some(Token { kind: '/', .. }) => self.parse_unary_operation(parser),
            Some(Token { kind: '[', .. }) => {
                let guard_span = parser.toks().current_span();
                parser.with_recursion_guard(guard_span, |parser| {
                    Self::parse_expression(parser, None, true, false)
                })
            }
            Some(Token { kind: '$', .. }) => Self::parse_variable(parser),
            Some(Token { kind: '&', .. }) => Self::parse_selector(parser),
            Some(Token { kind: '"', .. }) | Some(Token { kind: '\'', .. }) => Ok(parser
                .parse_interpolated_string()?
                .map_node(|s| AstExpr::String(s, parser.toks_mut().span_from(start)))),
            Some(Token { kind: '#', .. }) => self.parse_hash(parser),
            Some(Token { kind: '+', .. }) => self.parse_plus_expr(parser),
            Some(Token { kind: '-', .. }) => self.parse_minus_expr(parser),
            Some(Token { kind: '!', .. }) => Self::parse_important_expr(parser),
            Some(Token { kind: 'u', .. }) | Some(Token { kind: 'U', .. }) => {
                if matches!(parser.toks().peek_n(1), Some(Token { kind: '+', .. })) {
                    Self::parse_unicode_range(parser)
                } else {
                    self.parse_identifier_like(parser)
                }
            }
            Some(Token {
                kind: '0'..='9', ..
            })
            | Some(Token { kind: '.', .. }) => ValueParser::parse_number(parser),
            Some(Token {
                kind: 'a'..='z', ..
            })
            | Some(Token {
                kind: 'A'..='Z', ..
            })
            | Some(Token { kind: '_', .. })
            | Some(Token { kind: '\\', .. })
            | Some(Token {
                kind: '\u{80}'..=std::char::MAX,
                ..
            }) => self.parse_identifier_like(parser),
            Some(Token { kind: '%', .. }) => {
                parser.toks_mut().next();
                let span = parser.toks_mut().span_from(start);
                Ok(AstExpr::String(
                    StringExpr(
                        InterpolationBuilder::new_plain("%".to_owned()).finish(parser.arena()),
                        QuoteKind::None,
                    ),
                    span,
                )
                .span(span))
            }
            Some(..) | None => Err((
                "Expected expression.",
                parser.toks_mut().span_from(self.start),
            )
                .into()),
        }
    }

    fn resolve_one_operation(&mut self, parser: &mut P) -> SassResult<()> {
        let operator = self.binary_operators.as_mut().unwrap().pop().unwrap();
        let is_ambiguous_unary = self
            .ambiguous_unary
            .as_mut()
            .and_then(Vec::pop)
            .unwrap_or(false);
        let operands = self.operands.as_mut().unwrap();
        let left_bounds = self.operand_bounds.as_mut().and_then(Vec::pop);
        let right_bounds = self.single_expr_bounds;

        let left = operands.pop().unwrap();
        let right = match self.single_expression.take() {
            Some(val) => val,
            None => return Err(("Expected expression.", left.span).into()),
        };

        let span = left.span.merge(right.span);

        if is_ambiguous_unary && matches!(operator, BinaryOp::Plus | BinaryOp::Minus) {
            if let Some((left_start, left_end)) = left_bounds {
                let op_str = if operator == BinaryOp::Plus { "+" } else { "-" };
                let left_text = parser.toks().raw_text_range(left_start, left_end);
                let right_text = parser.toks().raw_text_range(right_bounds.0, right_bounds.1);

                parser.parse_time_warnings_mut().push((
                    Deprecation::StrictUnary,
                    span,
                    format!(
                        "This operation is parsed as:\n\n    {left_text} {op_str} {right_text}\n\n\
                         but you may have intended it to mean:\n\n    {left_text} ({op_str}{right_text})\n\n\
                         Add a space after {op_str} to clarify that it's meant to be a binary operation, or wrap\n\
                         it in parentheses to make it a unary operation. This will be an error in future\n\
                         versions of Sass.\n\n\
                         More info and automated migrator: https://sass-lang.com/d/strict-unary"
                    ),
                ));
            }
        }

        if self.allow_slash
            && !parser.flags().in_parens()
            && operator == BinaryOp::Div
            && left.node.is_slash_operand()
            && right.node.is_slash_operand()
        {
            self.single_expression =
                Some(AstExpr::slash(left.node, right.node, span, parser.arena()).span(span));
        } else {
            self.single_expression = Some(
                AstExpr::BinaryOp(parser.arena().alloc_node(BinaryOpExpr {
                    lhs: left.node,
                    op: operator,
                    rhs: right.node,
                    allows_slash: false,
                    span,
                }))
                .span(span),
            );
            self.allow_slash = false;
        }

        if let Some((left_start, _)) = left_bounds {
            self.single_expr_bounds = (left_start, right_bounds.1);
        }

        Ok(())
    }

    fn resolve_operations(&mut self, parser: &mut P) -> SassResult<()> {
        loop {
            let should_break = match self.binary_operators.as_ref() {
                Some(bin) => bin.is_empty(),
                None => true,
            };

            if should_break {
                break;
            }

            self.resolve_one_operation(parser)?;
        }

        Ok(())
    }

    fn add_single_expression(
        &mut self,
        expression: Spanned<AstExpr<'a>>,
        expr_start: usize,
        parser: &mut P,
    ) -> SassResult<()> {
        if self.single_expression.is_some() {
            // If we discover we're parsing a list whose first element is a division
            // operation, and we're in parentheses, reparse outside of a paren
            // context. This ensures that `(1/2 1)` doesn't perform division on its
            // first element.
            if parser.flags().in_parens() {
                parser.flags_mut().set(ContextFlags::IN_PARENS, false);

                if self.allow_slash {
                    self.reset_state(parser)?;

                    return Ok(());
                }
            }

            if self.space_expressions.is_none() {
                self.space_expressions = Some(Vec::new());
            }

            self.resolve_operations(parser)?;

            self.space_expressions
                .as_mut()
                .unwrap()
                .push(self.single_expression.take().unwrap());

            self.allow_slash = true;
        }

        self.single_expression = Some(expression);
        self.single_expr_bounds = (expr_start, parser.toks().cursor());

        Ok(())
    }

    fn add_operator(
        &mut self,
        op: Spanned<BinaryOp>,
        is_ambiguous_unary: bool,
        parser: &mut P,
    ) -> SassResult<()> {
        if parser.is_plain_css() && op.node != BinaryOp::Div && op.node != BinaryOp::SingleEq {
            return Err(("Operators aren't allowed in plain CSS.", op.span).into());
        }

        self.allow_slash = self.allow_slash && op.node == BinaryOp::Div;

        if self.binary_operators.is_none() {
            self.binary_operators = Some(Vec::new());
        }

        if self.operands.is_none() {
            self.operands = Some(Vec::new());
        }

        while let Some(last_op) = self.binary_operators.as_ref().unwrap_or(&Vec::new()).last() {
            if last_op.precedence() < op.precedence() {
                break;
            }

            self.resolve_one_operation(parser)?;
        }
        self.binary_operators
            .get_or_insert_with(Default::default)
            .push(op.node);
        self.ambiguous_unary
            .get_or_insert_with(Default::default)
            .push(is_ambiguous_unary);

        match self.single_expression.take() {
            Some(expr) => {
                self.operands.get_or_insert_with(Vec::new).push(expr);
                self.operand_bounds
                    .get_or_insert_with(Vec::new)
                    .push(self.single_expr_bounds);
            }
            None => return Err(("Expected expression.", op.span).into()),
        }

        // In indented syntax, allow newlines after binary operators so
        // expressions can span multiple lines (e.g., `$a: b +\nc`).
        let temporarily_consume_newlines = parser.is_indented()
            && !parser.is_consuming_newlines()
            && matches!(
                parser.toks().peek(),
                Some(Token {
                    kind: '\n' | '\r',
                    ..
                })
            );

        if temporarily_consume_newlines {
            parser.set_consume_newlines(true);
        }

        parser.whitespace()?;

        let right_start = parser.toks().cursor();
        self.single_expression = Some(self.parse_single_expression(parser)?);
        self.single_expr_bounds = (right_start, parser.toks().cursor());

        if temporarily_consume_newlines {
            parser.set_consume_newlines(false);
        }

        Ok(())
    }

    fn resolve_space_expressions(&mut self, parser: &mut P) -> SassResult<()> {
        self.resolve_operations(parser)?;

        if let Some(mut space_expressions) = self.space_expressions.take() {
            let single_expression = match self.single_expression.take() {
                Some(val) => val,
                None => return Err(("Expected expression.", parser.toks().current_span()).into()),
            };

            let span = single_expression.span;

            space_expressions.push(single_expression);

            self.single_expression = Some(
                AstExpr::List(ListExpr {
                    elems: parser.arena().alloc_nodes(space_expressions),
                    separator: ListSeparator::Space,
                    brackets: Brackets::None,
                })
                .span(span),
            );
        }

        Ok(())
    }

    fn parse_map(
        parser: &mut P,
        first: Spanned<AstExpr<'a>>,
        start: usize,
        restore_consume_newlines: bool,
    ) -> SassResult<Spanned<AstExpr<'a>>> {
        let mut pairs = vec![(first, parser.parse_expression_until_comma(false)?.node)];

        while parser.scan_char(',') {
            parser.whitespace()?;
            if !parser.looking_at_expression() {
                break;
            }

            let key = parser.parse_expression_until_comma(false)?;
            parser.expect_char(':')?;
            parser.whitespace()?;
            let value = parser.parse_expression_until_comma(false)?;
            pairs.push((key, value.node));
        }

        parser.expect_char(')')?;
        parser.set_consume_newlines(restore_consume_newlines);

        let pairs = parser.arena().alloc_nodes(pairs);

        Ok(AstExpr::Map(AstSassMap(pairs)).span(parser.toks_mut().span_from(start)))
    }

    fn parse_paren_expr(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let guard_span = parser.toks().current_span();
        parser.with_recursion_guard(guard_span, |parser| self.parse_paren_expr_inner(parser))
    }

    fn parse_paren_expr_inner(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        if parser.is_plain_css() {
            return Err((
                "Parentheses aren't allowed in plain CSS.",
                parser.toks().current_span(),
            )
                .into());
        }

        let was_in_parentheses = parser.flags().in_parens();
        parser.flags_mut().set(ContextFlags::IN_PARENS, true);
        let was_consuming_newlines = parser.is_consuming_newlines();

        parser.expect_char('(')?;
        parser.set_consume_newlines(true);
        parser.whitespace()?;
        if !parser.looking_at_expression() {
            parser.expect_char(')')?;
            parser.set_consume_newlines(was_consuming_newlines);
            parser
                .flags_mut()
                .set(ContextFlags::IN_PARENS, was_in_parentheses);
            return Ok(AstExpr::List(ListExpr {
                elems: &[],
                separator: ListSeparator::Undecided,
                brackets: Brackets::None,
            })
            .span(parser.toks_mut().span_from(start)));
        }

        let first = parser.parse_expression_until_comma(false)?;
        if parser.scan_char(':') {
            parser.whitespace()?;
            // Keep the first key's parenthesis context for the rest of the map.
            // This makes numeric slashes division unless we encounter a list.
            let map = Self::parse_map(parser, first, start, was_consuming_newlines);
            parser
                .flags_mut()
                .set(ContextFlags::IN_PARENS, was_in_parentheses);
            return map;
        }

        if !parser.scan_char(',') {
            parser.expect_char(')')?;
            parser.set_consume_newlines(was_consuming_newlines);
            parser
                .flags_mut()
                .set(ContextFlags::IN_PARENS, was_in_parentheses);
            // An enclosing operation includes both parentheses in its span.
            // The inner expression keeps its own span for nested warnings.
            return Ok(AstExpr::Paren(parser.arena().alloc_node(first.node))
                .span(parser.toks().span_from(start)));
        }

        parser.whitespace()?;

        let mut expressions = vec![first];

        loop {
            if !parser.looking_at_expression() {
                break;
            }
            expressions.push(parser.parse_expression_until_comma(false)?);
            if !parser.scan_char(',') {
                break;
            }
            parser.whitespace()?;
        }

        parser.expect_char(')')?;
        parser.set_consume_newlines(was_consuming_newlines);

        parser
            .flags_mut()
            .set(ContextFlags::IN_PARENS, was_in_parentheses);

        Ok(AstExpr::List(ListExpr {
            elems: parser.arena().alloc_nodes(expressions),
            separator: ListSeparator::Comma,
            brackets: Brackets::None,
        })
        .span(parser.toks_mut().span_from(start)))
    }

    fn parse_variable(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        let name = parser.parse_variable_name()?;

        if parser.is_plain_css() {
            return Err((
                "Sass variables aren't allowed in plain CSS.",
                parser.toks_mut().span_from(start),
            )
                .into());
        }

        Ok(AstExpr::Variable {
            name: Spanned {
                node: Identifier::from(name),
                span: parser.toks_mut().span_from(start),
            },
            namespace: None,
        }
        .span(parser.toks_mut().span_from(start)))
    }

    fn parse_selector(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        if parser.is_plain_css() {
            return Err((
                "The parent selector isn't allowed in plain CSS.",
                parser.toks().current_span(),
            )
                .into());
        }

        let start = parser.toks().cursor();

        parser.expect_char('&')?;

        if parser.toks().next_char_is('&') {
            // todo: emit a warning here
            //   warn(
            //       'In Sass, "&&" means two copies of the parent selector. You '
            //       'probably want to use "and" instead.',
            //       scanner.spanFrom(start));
            //   scanner.position--;
        }

        Ok(AstExpr::ParentSelector.span(parser.toks_mut().span_from(start)))
    }

    fn parse_hash(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        debug_assert!(matches!(
            parser.toks().peek(),
            Some(Token { kind: '#', .. })
        ));

        if matches!(parser.toks().peek_n(1), Some(Token { kind: '{', .. })) {
            return self.parse_identifier_like(parser);
        }

        parser.expect_char('#')?;

        if matches!(
            parser.toks().peek(),
            Some(Token {
                kind: '0'..='9',
                ..
            })
        ) {
            let color = self.parse_hex_color_contents(parser)?;
            return Ok(AstExpr::Color(color).span(parser.toks_mut().span_from(start)));
        }

        let after_hash = parser.toks().cursor();
        let ident = parser.parse_interpolated_identifier()?;
        if is_hex_color(&ident) {
            parser.toks_mut().set_cursor(after_hash);
            let color = self.parse_hex_color_contents(parser)?;
            return Ok(AstExpr::Color(color).span(parser.toks_mut().span_from(after_hash)));
        }

        let mut buffer = InterpolationBuilder::new();

        buffer.add_char('#');
        buffer.add_interpolation(ident);

        let span = parser.toks_mut().span_from(start);

        Ok(AstExpr::String(
            StringExpr(buffer.finish(parser.arena()), QuoteKind::None),
            span,
        )
        .span(span))
    }

    fn parse_hex_digit(&mut self, parser: &mut P) -> SassResult<u32> {
        match parser.toks().peek() {
            Some(Token { kind, .. }) if kind.is_ascii_hexdigit() => {
                parser.toks_mut().next();
                Ok(as_hex(kind))
            }
            _ => Err(("Expected hex digit.", parser.toks().current_span()).into()),
        }
    }

    fn parse_hex_color_contents(&mut self, parser: &mut P) -> SassResult<&'a AstColor<'a>> {
        let start = parser.toks().cursor();

        let digit1 = self.parse_hex_digit(parser)?;
        let digit2 = self.parse_hex_digit(parser)?;
        let digit3 = self.parse_hex_digit(parser)?;

        let red: u32;
        let green: u32;
        let blue: u32;
        let mut alpha: f64 = 1.0;

        if parser.next_is_hex() {
            let digit4 = self.parse_hex_digit(parser)?;

            if parser.next_is_hex() {
                red = (digit1 << 4) + digit2;
                green = (digit3 << 4) + digit4;
                blue = (self.parse_hex_digit(parser)? << 4) + self.parse_hex_digit(parser)?;

                if parser.next_is_hex() {
                    alpha = ((self.parse_hex_digit(parser)? << 4) + self.parse_hex_digit(parser)?)
                        as f64
                        / 0xff as f64;
                }
            } else {
                // #abcd
                red = (digit1 << 4) + digit1;
                green = (digit2 << 4) + digit2;
                blue = (digit3 << 4) + digit3;
                alpha = ((digit4 << 4) + digit4) as f64 / 0xff as f64;
            }
        } else {
            // #abc
            red = (digit1 << 4) + digit1;
            green = (digit2 << 4) + digit2;
            blue = (digit3 << 4) + digit3;
        }

        // Sass preserves the spelling only for hex colors without an alpha
        // component, even when an explicit alpha is fully opaque.
        let literal = if matches!(parser.toks().cursor() - start, 3 | 6) {
            Some(
                &*parser
                    .arena()
                    .alloc_str(&parser.toks_mut().raw_text(start - 1)),
            )
        } else {
            None
        };

        Ok(parser.arena().alloc_node(AstColor {
            red: f64::from(red),
            green: f64::from(green),
            blue: f64::from(blue),
            alpha,
            literal,
        }))
    }

    fn parse_unary_operation(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let op_span = parser.toks().current_span();
        let operator = Self::expect_unary_operator(parser)?;

        if parser.is_plain_css() && operator != UnaryOp::Div {
            return Err(("Operators aren't allowed in plain CSS.", op_span).into());
        }

        parser.whitespace()?;

        let operand = self.parse_single_expression(parser)?;

        let span = op_span.merge(parser.toks().current_span());

        Ok(AstExpr::UnaryOp(operator, parser.arena().alloc_node(operand.node), span).span(span))
    }

    fn expect_unary_operator(parser: &mut P) -> SassResult<UnaryOp> {
        let span = parser.toks().current_span();
        Ok(match parser.toks_mut().next() {
            Some(Token { kind: '+', .. }) => UnaryOp::Plus,
            Some(Token { kind: '-', .. }) => UnaryOp::Neg,
            Some(Token { kind: '/', .. }) => UnaryOp::Div,
            Some(..) | None => return Err(("Expected unary operator.", span).into()),
        })
    }

    fn consume_natural_number(parser: &mut P) -> SassResult<()> {
        if !matches!(
            parser.toks_mut().next(),
            Some(Token {
                kind: '0'..='9',
                ..
            })
        ) {
            return Err(("Expected digit.", parser.toks().prev_span()).into());
        }

        while matches!(
            parser.toks().peek(),
            Some(Token {
                kind: '0'..='9',
                ..
            })
        ) {
            parser.toks_mut().next();
        }

        Ok(())
    }

    fn parse_number(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();

        if !parser.scan_char('+') {
            parser.scan_char('-');
        }

        let after_sign = parser.toks().cursor();

        if !parser.toks().next_char_is('.') {
            ValueParser::consume_natural_number(parser)?;
        }

        ValueParser::try_decimal(parser, parser.toks().cursor() != after_sign)?;
        ValueParser::try_exponent(parser)?;

        // Numeric literals are bounded-length in practice, so we feed `str::parse`
        // from a stack buffer instead of allocating a `String`; a pathological
        // literal that overflows the buffer falls back to the heap path. This
        // keeps `str::parse::<f64>` as the sole numeric authority for bit-exactness.
        const STACK_CAP: usize = 64;
        let mut stack_buf = [0u8; STACK_CAP];
        let mut len = 0;
        let mut overflowed = false;

        for c in parser.toks().raw_chars(start) {
            if len >= STACK_CAP {
                overflowed = true;
                break;
            }
            // Every char consumed above (sign, digits, '.', 'e'/'E') is ASCII,
            // so this cast preserves the byte value exactly.
            stack_buf[len] = c as u8;
            len += 1;
        }

        let number: f64 = if overflowed {
            parser.toks_mut().raw_text(start).parse().unwrap()
        } else {
            std::str::from_utf8(&stack_buf[..len])
                .unwrap()
                .parse()
                .unwrap()
        };

        let unit = if parser.scan_char('%') {
            Unit::Percent
        } else if parser.looking_at_identifier()
            && (!matches!(parser.toks().peek(), Some(Token { kind: '-', .. }))
                || !matches!(parser.toks().peek_n(1), Some(Token { kind: '-', .. })))
        {
            Unit::from(parser.parse_identifier(false, true)?)
        } else {
            Unit::None
        };

        Ok(AstExpr::Number {
            n: Number::from(number),
            unit: LiteralUnit::new(unit).expect("a number literal's unit is never complex"),
        }
        .span(parser.toks_mut().span_from(start)))
    }

    /// Consumes a trailing `.digits` decimal part, if present. The consumed
    /// text is recovered later from the token buffer (see `parse_number`), so
    /// this only needs to advance the cursor, not build a `String`.
    fn try_decimal(parser: &mut P, allow_trailing_dot: bool) -> SassResult<()> {
        if !matches!(parser.toks().peek(), Some(Token { kind: '.', .. })) {
            return Ok(());
        }

        match parser.toks().peek_n(1) {
            Some(Token { kind, .. }) if !kind.is_ascii_digit() => {
                if allow_trailing_dot {
                    return Ok(());
                }

                return Err(("Expected digit.", parser.toks().current_span()).into());
            }
            Some(..) => {}
            None => return Err(("Expected digit.", parser.toks().current_span()).into()),
        }

        parser.expect_char('.')?;

        while matches!(parser.toks().peek(), Some(Token { kind, .. }) if kind.is_ascii_digit()) {
            parser.toks_mut().next();
        }

        Ok(())
    }

    /// Consumes a trailing `e`/`E` exponent part, if present. See `try_decimal`
    /// for why the consumed text doesn't need to be collected here.
    fn try_exponent(parser: &mut P) -> SassResult<()> {
        match parser.toks().peek() {
            Some(Token {
                kind: 'e' | 'E', ..
            }) => {}
            _ => return Ok(()),
        }

        let next = match parser.toks().peek_n(1) {
            Some(Token {
                kind: kind @ ('0'..='9' | '-' | '+'),
                ..
            }) => kind,
            _ => return Ok(()),
        };

        parser.toks_mut().next();

        if next == '+' || next == '-' {
            parser.toks_mut().next();
        }

        match parser.toks().peek() {
            Some(Token {
                kind: '0'..='9', ..
            }) => {}
            _ => return Err(("Expected digit.", parser.toks().current_span()).into()),
        }

        while matches!(parser.toks().peek(), Some(Token { kind, .. }) if kind.is_ascii_digit()) {
            parser.toks_mut().next();
        }

        Ok(())
    }

    fn parse_plus_expr(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        debug_assert!(parser.toks().next_char_is('+'));

        match parser.toks().peek_n(1) {
            Some(Token {
                kind: '0'..='9' | '.',
                ..
            }) => ValueParser::parse_number(parser),
            _ => self.parse_unary_operation(parser),
        }
    }

    fn parse_minus_expr(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        debug_assert!(parser.toks().next_char_is('-'));

        if matches!(
            parser.toks().peek_n(1),
            Some(Token {
                kind: '0'..='9' | '.',
                ..
            })
        ) {
            return ValueParser::parse_number(parser);
        }

        if parser.looking_at_interpolated_identifier() {
            return self.parse_identifier_like(parser);
        }

        self.parse_unary_operation(parser)
    }

    fn parse_important_expr(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        parser.expect_char('!')?;
        let was_cn = parser.is_consuming_newlines();
        parser.set_consume_newlines(true);
        parser.whitespace()?;
        parser.set_consume_newlines(was_cn);
        parser.expect_identifier("important", false)?;

        let span = parser.toks_mut().span_from(start);

        Ok(AstExpr::String(
            StringExpr(
                InterpolationBuilder::new_plain("!important".to_owned()).finish(parser.arena()),
                QuoteKind::None,
            ),
            span,
        )
        .span(span))
    }

    fn parse_identifier_like(&mut self, parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        if let Some(func) = P::IDENTIFIER_LIKE {
            return func(parser);
        }

        let start = parser.toks().cursor();

        let identifier = parser.parse_interpolated_identifier()?;

        let ident_span = parser.toks_mut().span_from(start);

        let plain = identifier.as_plain();
        // Most identifiers are already all-lowercase (function names, custom
        // idents, css keywords), so only allocate a lowercase copy when the
        // identifier actually contains an uppercase ASCII letter.
        let lower_owned = plain
            .filter(|p| p.bytes().any(|b| b.is_ascii_uppercase()))
            .map(str::to_ascii_lowercase);

        if let Some(plain) = plain {
            if plain == "if" && parser.toks().next_char_is('(') {
                // Dart Sass disambiguates the two if() grammars by trying
                // legacy syntax first and falling back to modern CSS syntax
                // only when the legacy parse fails. In particular, a
                // parenthesized legacy condition starts with `if((` but is
                // not CSS syntax.
                let args_start = parser.toks().cursor();
                let warning_count = parser.parse_time_warnings_mut().len();
                let was_consuming_newlines = parser.is_consuming_newlines();
                match parser.parse_argument_invocation(false, false) {
                    Ok(call_args) => {
                        let args_end = parser.toks().cursor();
                        let span = call_args.span;

                        let message = Self::legacy_if_deprecation_message(
                            parser, &call_args, args_start, args_end,
                        );
                        parser.parse_time_warnings_mut().push((
                            Deprecation::IfFunction,
                            span,
                            message,
                        ));

                        return Ok(
                            AstExpr::If(parser.arena().alloc_node(Ternary(call_args))).span(span)
                        );
                    }
                    Err(_) => {
                        parser.toks_mut().set_cursor(args_start);
                        parser.set_consume_newlines(was_consuming_newlines);
                        parser.parse_time_warnings_mut().truncate(warning_count);
                        return super::css_if::parse_css_if(parser, start);
                    }
                }
            } else if plain == "not" {
                // In indented syntax, allow newlines after `not` so expressions
                // can span multiple lines (e.g., `$a: not\nb`).
                let temporarily_consume_newlines = parser.is_indented()
                    && !parser.is_consuming_newlines()
                    && matches!(
                        parser.toks().peek(),
                        Some(Token {
                            kind: '\n' | '\r',
                            ..
                        })
                    );

                if temporarily_consume_newlines {
                    parser.set_consume_newlines(true);
                }

                parser.whitespace()?;

                let value = self.parse_single_expression(parser)?;

                if temporarily_consume_newlines {
                    parser.set_consume_newlines(false);
                }

                let span = parser.toks_mut().span_from(start);

                return Ok(AstExpr::UnaryOp(
                    UnaryOp::Not,
                    parser.arena().alloc_node(value.node),
                    span,
                )
                .span(span));
            }

            let lower_ref: &str = lower_owned.as_deref().unwrap_or(plain);

            if !parser.toks().next_char_is('(') {
                match plain {
                    "null" => return Ok(AstExpr::Null.span(parser.toks_mut().span_from(start))),
                    "true" => return Ok(AstExpr::True.span(parser.toks_mut().span_from(start))),
                    "false" => return Ok(AstExpr::False.span(parser.toks_mut().span_from(start))),
                    _ => {}
                }

                if let Some(color) = NAMED_COLORS.get_by_name(lower_ref) {
                    return Ok(AstExpr::Color(parser.arena().alloc_node(AstColor {
                        red: f64::from(color[0]),
                        green: f64::from(color[1]),
                        blue: f64::from(color[2]),
                        alpha: f64::from(color[3]) / 255.0,
                        literal: Some(parser.arena().alloc_str(plain)),
                    }))
                    .span(parser.toks_mut().span_from(start)));
                }
            }

            if let Some(func) =
                ValueParser::try_parse_special_function(parser, lower_ref, plain, start)?
            {
                return Ok(func);
            }
        }

        match parser.toks().peek() {
            Some(Token { kind: '.', .. }) => {
                if matches!(parser.toks().peek_n(1), Some(Token { kind: '.', .. })) {
                    return Ok(AstExpr::String(
                        StringExpr(identifier.finish(parser.arena()), QuoteKind::None),
                        parser.toks_mut().span_from(start),
                    )
                    .span(parser.toks_mut().span_from(start)));
                }
                parser.toks_mut().next();

                match plain {
                    Some(s) => Self::namespaced_expression(
                        Spanned {
                            node: Identifier::from(s),
                            span: ident_span,
                        },
                        start,
                        parser,
                    ),
                    None => Err(("Interpolation isn't allowed in namespaces.", ident_span).into()),
                }
            }
            Some(Token { kind: '(', .. }) => {
                if let Some(plain) = plain {
                    let arguments = parser
                        .parse_argument_invocation(false, plain.eq_ignore_ascii_case("var"))?;

                    let is_css_custom = plain.starts_with("--");
                    let original_name = if plain.eq_ignore_ascii_case("url") {
                        "url"
                    } else {
                        plain
                    };
                    Ok(
                        AstExpr::FunctionCall(parser.arena().alloc_node(FunctionCallExpr {
                            namespace: None,
                            name: Identifier::from(plain),
                            original_name: parser.arena().alloc_str(original_name),
                            arguments: parser.arena().alloc_node(arguments),
                            span: parser.toks_mut().span_from(start),
                            is_css_custom_function: is_css_custom,
                        }))
                        .span(parser.toks_mut().span_from(start)),
                    )
                } else {
                    let arguments = parser.parse_argument_invocation(false, false)?;
                    Ok(AstExpr::InterpolatedFunction(parser.arena().alloc_node(
                        InterpolatedFunction {
                            name: identifier.finish(parser.arena()),
                            arguments,
                            span: parser.toks_mut().span_from(start),
                        },
                    ))
                    .span(parser.toks_mut().span_from(start)))
                }
            }
            _ => Ok(AstExpr::String(
                StringExpr(identifier.finish(parser.arena()), QuoteKind::None),
                parser.toks_mut().span_from(start),
            )
            .span(parser.toks_mut().span_from(start))),
        }
    }

    /// Builds the `if-function` deprecation message (dart-sass's
    /// `Deprecation.ifFunction`) for a legacy `if($condition, $if-true,
    /// $if-false)` call.
    ///
    /// The `Suggestion:` line reconstructs the modern CSS-if syntax using
    /// the *source text* of each argument (recovered via a top-level-comma
    /// split of the raw `(...)` text, since `ArgumentInvocation` doesn't
    /// retain per-argument spans) — this is only attempted for the exact
    /// shape dart-sass's `modernSuggestion` getter accepts (3 positional
    /// args, no named/rest/keyword-rest); any other shape omits the
    /// suggestion entirely, matching dart exactly.
    fn legacy_if_deprecation_message(
        parser: &mut P,
        call_args: &ArgumentInvocation<'a>,
        args_start: usize,
        args_end: usize,
    ) -> String {
        const BASE: &str =
            "The Sass if() syntax is deprecated in favor of the modern CSS syntax.\n\n";
        const FOOTER: &str = "More info: https://sass-lang.com/d/if-function";

        let suggestion = if call_args.positional.len() == 3
            && call_args.named.is_empty()
            && call_args.rest.is_none()
            && call_args.keyword_rest.is_none()
        {
            let full = parser.toks().raw_text_range(args_start, args_end);
            full.strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .and_then(|inner| split_top_level_commas(inner, 3))
                .map(|parts| {
                    let condition = add_leading_zero_to_bare_decimals(parts[0].trim());
                    let if_true = add_leading_zero_to_bare_decimals(parts[1].trim());
                    let if_false = add_leading_zero_to_bare_decimals(parts[2].trim());

                    if matches!(call_args.positional[2], AstExpr::Null) {
                        format!("Suggestion: if(sass({condition}): {if_true})\n\n")
                    } else if matches!(call_args.positional[1], AstExpr::Null) {
                        format!("Suggestion: if(not sass({condition}): {if_false})\n\n")
                    } else {
                        format!(
                            "Suggestion: if(sass({condition}): {if_true}; else: {if_false})\n\n"
                        )
                    }
                })
        } else {
            None
        };

        format!("{BASE}{}{FOOTER}", suggestion.unwrap_or_default())
    }

    fn namespaced_expression(
        namespace: Spanned<Identifier>,
        start: usize,
        parser: &mut P,
    ) -> SassResult<Spanned<AstExpr<'a>>> {
        if parser.toks().next_char_is('$') {
            let name_start = parser.toks().cursor();
            let name = parser.parse_variable_name()?;
            let span = parser.toks_mut().span_from(start);
            P::assert_public(&name, span)?;

            if parser.is_plain_css() {
                return Err(("Module namespaces aren't allowed in plain CSS.", span).into());
            }

            return Ok(AstExpr::Variable {
                name: Spanned {
                    node: Identifier::from(name),
                    span: parser.toks_mut().span_from(name_start),
                },
                namespace: Some(namespace),
            }
            .span(span));
        }

        let name = parser.parse_public_identifier()?;
        let args = parser.parse_argument_invocation(false, false)?;
        let span = parser.toks_mut().span_from(start);

        if parser.is_plain_css() {
            return Err(("Module namespaces aren't allowed in plain CSS.", span).into());
        }

        Ok(
            AstExpr::FunctionCall(parser.arena().alloc_node(FunctionCallExpr {
                namespace: Some(namespace),
                name: Identifier::from(&name),
                original_name: parser.arena().alloc_str(&name),
                arguments: parser.arena().alloc_node(args),
                span,
                is_css_custom_function: false,
            }))
            .span(span),
        )
    }

    fn parse_unicode_range(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = parser.toks().cursor();
        parser.expect_ident_char('u', false)?;
        parser.expect_char('+')?;

        let mut first_range_length = 0;

        while let Some(next) = parser.toks().peek() {
            if !next.kind.is_ascii_hexdigit() {
                break;
            }

            parser.toks_mut().next();
            first_range_length += 1;
        }

        let mut has_question_mark = false;

        while parser.scan_char('?') {
            has_question_mark = true;
            first_range_length += 1;
        }

        let span = parser.toks_mut().span_from(start);
        if first_range_length == 0 {
            return Err(("Expected hex digit or \"?\".", parser.toks().current_span()).into());
        } else if first_range_length > 6 {
            return Err(("Expected at most 6 digits.", span).into());
        } else if has_question_mark {
            return Ok(AstExpr::String(
                StringExpr(
                    InterpolationBuilder::new_plain(parser.toks_mut().raw_text(start))
                        .finish(parser.arena()),
                    QuoteKind::None,
                ),
                span,
            )
            .span(span));
        }

        if parser.scan_char('-') {
            let second_range_start = parser.toks().cursor();
            let mut second_range_length = 0;

            while let Some(next) = parser.toks().peek() {
                if !next.kind.is_ascii_hexdigit() {
                    break;
                }

                parser.toks_mut().next();
                second_range_length += 1;
            }

            if second_range_length == 0 {
                return Err(("Expected hex digit.", parser.toks().current_span()).into());
            } else if second_range_length > 6 {
                return Err((
                    "Expected at most 6 digits.",
                    parser.toks_mut().span_from(second_range_start),
                )
                    .into());
            }
        }

        if parser.looking_at_interpolated_identifier_body() {
            return Err(("Expected end of identifier.", parser.toks().current_span()).into());
        }

        let span = parser.toks_mut().span_from(start);

        Ok(AstExpr::String(
            StringExpr(
                InterpolationBuilder::new_plain(parser.toks_mut().raw_text(start))
                    .finish(parser.arena()),
                QuoteKind::None,
            ),
            span,
        )
        .span(span))
    }

    pub(crate) fn try_parse_special_function(
        parser: &mut P,
        name: &str,
        original_name: &str,
        start: usize,
    ) -> SassResult<Option<Spanned<AstExpr<'a>>>> {
        let normalized = unvendor(name);

        let before_special_function = parser.toks().cursor();
        if normalized == "url" && original_name != name {
            let was_consuming_newlines = parser.is_consuming_newlines();
            parser.set_consume_newlines(true);
            parser.whitespace()?;
            parser.set_consume_newlines(was_consuming_newlines);
        }

        if matches!(parser.toks().peek(), Some(Token { kind: '(', .. })) {
            if let Some(calculation) = ValueParser::try_parse_calculation(parser, name, start)? {
                return Ok(Some(calculation));
            }

            // When unprefixed calc() parsing fails and returns None (dynamic
            // content detected), skip the CSS passthrough below and fall
            // through to the regular function call path, which properly
            // evaluates Sass variables and expressions. Prefixed calc
            // (e.g. -a-calc) still uses CSS passthrough.
            if name == "calc" {
                return Ok(None);
            }
        } else {
            parser.toks_mut().set_cursor(before_special_function);
        }

        let mut buffer;

        // `type()` is a special function only when unprefixed
        if name == "type" {
            if !parser.scan_char('(') {
                return Ok(None);
            }
            buffer = InterpolationBuilder::new_plain(name.to_owned());
            buffer.add_char('(');

            buffer
                .add_interpolation(parser.parse_interpolated_declaration_value(false, true, true)?);
            parser.expect_char(')')?;
            buffer.add_char(')');

            return Ok(Some(
                AstExpr::String(
                    StringExpr(buffer.finish(parser.arena()), QuoteKind::None),
                    parser.toks_mut().span_from(start),
                )
                .span(parser.toks_mut().span_from(start)),
            ));
        }

        match normalized {
            "calc" | "element" | "expression" => {
                if !parser.scan_char('(') {
                    return Ok(None);
                }

                buffer = InterpolationBuilder::new_plain(name.to_owned());
                buffer.add_char('(');
            }
            "progid" => {
                if !parser.scan_char(':') {
                    return Ok(None);
                }
                buffer = InterpolationBuilder::new_plain(name.to_owned());
                buffer.add_char(':');

                while let Some(Token { kind, .. }) = parser.toks().peek() {
                    if !kind.is_alphabetic() && kind != '.' {
                        break;
                    }
                    buffer.add_char(kind);
                    parser.toks_mut().next();
                }
                parser.expect_char('(')?;
                buffer.add_char('(');
            }
            "url" => {
                let contents = parser.try_url_contents(None)?;
                if contents.is_some() && normalized == "url" && name != "url" {
                    let span = parser.toks_mut().span_from(start);
                    parser.parse_time_warnings_mut().push((
                        Deprecation::FunctionName,
                        span,
                        "Vendor-prefixed url() functions will no longer have special parsing in a future release of Dart Sass. Once that happens, this argument will be parsed as SassScript. To preserve current behavior:\n\nnull(#{\"url()\"})\n\nMore info: https://sass-lang.com/d/function-name"
                            .to_string(),
                    ));
                }
                return Ok(contents.map(|contents| {
                    AstExpr::String(
                        StringExpr(contents.finish(parser.arena()), QuoteKind::None),
                        parser.toks_mut().span_from(start),
                    )
                    .span(parser.toks_mut().span_from(start))
                }));
            }
            _ => return Ok(None),
        }

        buffer.add_interpolation(parser.parse_interpolated_declaration_value(false, true, true)?);
        parser.expect_char(')')?;
        buffer.add_char(')');

        if normalized == "expression" && name != "expression" {
            let span = parser.toks_mut().span_from(start);
            parser.parse_time_warnings_mut().push((
                Deprecation::FunctionName,
                span,
                format!(
                    "Vendor-prefixed expression() functions will no longer have special parsing in a future release of Dart Sass. Once that happens, this argument will be parsed as SassScript. To preserve current behavior:\n\n{name}(#{{\"\"}})\n\nMore info: https://sass-lang.com/d/function-name"
                ),
            ));
        }

        Ok(Some(
            AstExpr::String(
                StringExpr(buffer.finish(parser.arena()), QuoteKind::None),
                parser.toks_mut().span_from(start),
            )
            .span(parser.toks_mut().span_from(start)),
        ))
    }

    /// Quick scan of calc() content for dynamic elements ($variables,
    /// var(), env()) that can't be fully validated at parse time. When
    /// present, space-separated values should be allowed and the
    /// calculation parser falls back to a regular function call.
    /// Cursor must be at `(`. Resets cursor after scanning.
    fn scan_for_dynamic_calc_content(parser: &mut P) -> bool {
        let start = parser.toks().cursor();
        let mut parens = 0i32;

        while let Some(tok) = parser.toks_mut().next() {
            match tok.kind {
                '(' => parens += 1,
                ')' => {
                    parens -= 1;
                    if parens < 0 {
                        break;
                    }
                }
                '$' if parser
                    .toks()
                    .peek()
                    .is_some_and(|t| t.kind.is_ascii_alphabetic() || t.kind == '_') =>
                {
                    parser.toks_mut().set_cursor(start);
                    return true;
                }
                '#' if parser.toks().peek().is_some_and(|t| t.kind == '{') => {
                    parser.toks_mut().set_cursor(start);
                    return true;
                }
                'v' | 'V' | 'e' | 'E' => {
                    // Check for var( or env(
                    let remaining_start = parser.toks().cursor();
                    let mut name = String::from(tok.kind);
                    while let Some(t) = parser.toks().peek() {
                        if t.kind.is_ascii_alphanumeric() || t.kind == '-' || t.kind == '_' {
                            name.push(t.kind);
                            parser.toks_mut().next();
                        } else {
                            break;
                        }
                    }
                    let lower = name.to_ascii_lowercase();
                    if (lower == "var" || lower == "env")
                        && matches!(parser.toks().peek(), Some(Token { kind: '(', .. }))
                    {
                        parser.toks_mut().set_cursor(start);
                        return true;
                    }
                    parser.toks_mut().set_cursor(remaining_start);
                }
                _ => {}
            }
        }

        parser.toks_mut().set_cursor(start);
        false
    }

    fn contains_calculation_interpolation(parser: &mut P) -> SassResult<bool> {
        let mut parens = 0;
        let mut brackets = Vec::new();
        let mut has_interpolation = false;
        let mut has_top_level_comma = false;

        let start = parser.toks().cursor();

        // If the first non-whitespace character can't start a calculation
        // value, don't use the greedy interpolation path — let the normal
        // parser run so it produces the proper error message.
        if let Some(first) = parser.toks().peek() {
            if !matches!(
                first.kind,
                '+' | '-' | '.' | '0'
                    ..='9' | '$' | '(' | '#' | '\'' | '"' | ' ' | '\t' | '\n' | '\r'
            ) && !first.kind.is_ascii_alphabetic()
                && first.kind != '_'
            {
                return Ok(false);
            }
        }

        while let Some(next) = parser.toks().peek() {
            match next.kind {
                '\\' => {
                    parser.toks_mut().next();
                    // todo: i wonder if this can be broken (not for us but dart-sass)
                    parser.toks_mut().next();
                }
                '/' => {
                    if !parser.scan_comment()? {
                        parser.toks_mut().next();
                    }
                }
                '\'' | '"' => {
                    parser.parse_interpolated_string()?;
                }
                '#' => {
                    if parens == 0
                        && matches!(parser.toks().peek_n(1), Some(Token { kind: '{', .. }))
                    {
                        has_interpolation = true;
                    }
                    parser.toks_mut().next();
                }
                ',' => {
                    if parens == 0 && brackets.is_empty() {
                        has_top_level_comma = true;
                    }
                    parser.toks_mut().next();
                }
                '(' | '{' | '[' => {
                    if next.kind == '(' {
                        parens += 1;
                    }
                    brackets.push(opposite_bracket(next.kind));
                    parser.toks_mut().next();
                }
                ')' | '}' | ']' => {
                    if next.kind == ')' {
                        parens -= 1;
                    }
                    if brackets.is_empty() || brackets.pop() != Some(next.kind) {
                        parser.toks_mut().set_cursor(start);
                        // When there are multiple comma-separated arguments,
                        // don't use the greedy interpolation path — parse each
                        // argument individually so they can be resolved separately
                        return Ok(has_interpolation && !has_top_level_comma);
                    }
                    parser.toks_mut().next();
                }
                _ => {
                    parser.toks_mut().next();
                }
            }
        }

        parser.toks_mut().set_cursor(start);
        Ok(false)
    }

    fn try_parse_calculation_interpolation(
        parser: &mut P,
        start: usize,
    ) -> SassResult<Option<AstExpr<'a>>> {
        Ok(
            if ValueParser::contains_calculation_interpolation(parser)? {
                Some(AstExpr::String(
                    StringExpr(
                        parser
                            .parse_interpolated_declaration_value(false, false, true)?
                            .finish(parser.arena()),
                        QuoteKind::None,
                    ),
                    parser.toks_mut().span_from(start),
                ))
            } else {
                None
            },
        )
    }

    fn parse_calculation_value(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        match parser.toks().peek() {
            Some(Token {
                kind: sign @ ('+' | '-'),
                ..
            }) if !matches!(
                parser.toks().peek_n(1),
                Some(Token {
                    kind: '.' | '0'..='9',
                    ..
                })
            ) && parser
                .toks()
                .peek_n(1)
                .is_some_and(|t| t.kind.is_ascii_alphabetic() || t.kind == '_') =>
            {
                let start = parser.toks().cursor();
                parser.toks_mut().next();
                let value = ValueParser::parse_calculation_value(parser)?;
                if sign == '-' {
                    let span = parser.toks_mut().span_from(start);
                    Ok(
                        AstExpr::UnaryOp(UnaryOp::Neg, parser.arena().alloc_node(value.node), span)
                            .span(span),
                    )
                } else {
                    Ok(value)
                }
            }
            Some(Token {
                kind: '+' | '-' | '.' | '0'..='9',
                ..
            }) => ValueParser::parse_number(parser),
            Some(Token { kind: '$', .. }) => ValueParser::parse_variable(parser),
            Some(Token { kind: '(', .. }) => {
                let start = parser.toks().cursor();
                parser.toks_mut().next();

                let value = match ValueParser::try_parse_calculation_interpolation(parser, start)? {
                    Some(v) => v,
                    None => {
                        parser.whitespace()?;
                        ValueParser::parse_calculation_sum(parser)?.node
                    }
                };

                parser.whitespace()?;
                parser.expect_char(')')?;

                Ok(AstExpr::Paren(parser.arena().alloc_node(value))
                    .span(parser.toks_mut().span_from(start)))
            }
            Some(Token { kind: '#', .. })
                if matches!(parser.toks().peek_n(1), Some(Token { kind: '{', .. })) =>
            {
                let start = parser.toks().cursor();
                let interpolation = parser.parse_single_interpolation()?;
                let span = parser.toks_mut().span_from(start);
                Ok(AstExpr::String(
                    StringExpr(interpolation.finish(parser.arena()), QuoteKind::None),
                    span,
                )
                .span(span))
            }
            _ if !parser.looking_at_identifier() => Err((
                "Expected number, variable, function, or calculation.",
                parser.toks().current_span(),
            )
                .into()),
            _ => {
                let start = parser.toks().cursor();
                let ident = parser.parse_identifier(false, false)?;
                let ident_span = parser.toks_mut().span_from(start);
                if parser.scan_char('.') {
                    return ValueParser::namespaced_expression(
                        Spanned {
                            node: Identifier::from(&ident),
                            span: ident_span,
                        },
                        start,
                        parser,
                    );
                }

                if !parser.toks().next_char_is('(') {
                    let lowercase = ident.to_ascii_lowercase();
                    match lowercase.as_str() {
                        "pi" => {
                            return Ok(AstExpr::Number {
                                n: Number(std::f64::consts::PI),
                                unit: LiteralUnit::NONE,
                            }
                            .span(parser.toks_mut().span_from(start)));
                        }
                        "e" => {
                            return Ok(AstExpr::Number {
                                n: Number(std::f64::consts::E),
                                unit: LiteralUnit::NONE,
                            }
                            .span(parser.toks_mut().span_from(start)));
                        }
                        "infinity" => {
                            return Ok(AstExpr::Number {
                                n: Number(f64::INFINITY),
                                unit: LiteralUnit::NONE,
                            }
                            .span(parser.toks_mut().span_from(start)));
                        }
                        "nan" => {
                            return Ok(AstExpr::Number {
                                n: Number(f64::NAN),
                                unit: LiteralUnit::NONE,
                            }
                            .span(parser.toks_mut().span_from(start)));
                        }
                        _ => {
                            let span = parser.toks_mut().span_from(start);
                            return Ok(AstExpr::String(
                                StringExpr(
                                    InterpolationBuilder::new_plain(ident).finish(parser.arena()),
                                    QuoteKind::None,
                                ),
                                span,
                            )
                            .span(span));
                        }
                    }
                }

                let lowercase = ident.to_ascii_lowercase();
                let calculation =
                    ValueParser::try_parse_calculation_inner(parser, &lowercase, start, true)?;

                if let Some(calc) = calculation {
                    Ok(calc)
                } else if lowercase == "if" {
                    Ok(AstExpr::If(
                        parser
                            .arena()
                            .alloc_node(Ternary(parser.parse_argument_invocation(false, false)?)),
                    )
                    .span(parser.toks_mut().span_from(start)))
                } else {
                    let is_css_custom = ident.starts_with("--");
                    Ok(AstExpr::FunctionCall(
                        parser.arena().alloc_node(FunctionCallExpr {
                            namespace: None,
                            name: Identifier::from(&ident),
                            original_name: parser.arena().alloc_str(&ident),
                            arguments: parser
                                .arena()
                                .alloc_node(parser.parse_argument_invocation(false, false)?),
                            span: parser.toks_mut().span_from(start),
                            is_css_custom_function: is_css_custom,
                        }),
                    )
                    .span(parser.toks_mut().span_from(start)))
                }
            }
        }
    }
    fn parse_calculation_product(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let mut product = ValueParser::parse_calculation_value(parser)?;

        loop {
            parser.whitespace()?;
            match parser.toks().peek() {
                Some(Token {
                    kind: op @ ('*' | '/'),
                    ..
                }) => {
                    parser.toks_mut().next();
                    parser.whitespace()?;

                    let rhs = ValueParser::parse_calculation_value(parser)?;

                    let span = product.span.merge(rhs.span);

                    product.node = AstExpr::BinaryOp(parser.arena().alloc_node(BinaryOpExpr {
                        lhs: product.node,
                        op: if op == '*' {
                            BinaryOp::Mul
                        } else {
                            BinaryOp::Div
                        },
                        rhs: rhs.node,
                        allows_slash: false,
                        span,
                    }));

                    product.span = span;
                }
                _ => return Ok(product),
            }
        }
    }
    fn parse_calculation_sum(parser: &mut P) -> SassResult<Spanned<AstExpr<'a>>> {
        let mut sum = ValueParser::parse_calculation_product(parser)?;

        loop {
            match parser.toks().peek() {
                Some(Token {
                    kind: next @ ('+' | '-'),
                    ..
                }) => {
                    if !matches!(
                        parser.toks().peek_n_backwards(1),
                        Some(Token {
                            kind: ' ' | '\t' | '\r' | '\n',
                            ..
                        })
                    ) || !matches!(
                        parser.toks().peek_n(1),
                        Some(Token {
                            kind: ' ' | '\t' | '\r' | '\n',
                            ..
                        })
                    ) {
                        return Err((
                            "\"+\" and \"-\" must be surrounded by whitespace in calculations.",
                            parser.toks().current_span(),
                        )
                            .into());
                    }

                    parser.toks_mut().next();
                    parser.whitespace()?;

                    let rhs = ValueParser::parse_calculation_product(parser)?;

                    let span = sum.span.merge(rhs.span);

                    sum = AstExpr::BinaryOp(parser.arena().alloc_node(BinaryOpExpr {
                        lhs: sum.node,
                        op: if next == '+' {
                            BinaryOp::Plus
                        } else {
                            BinaryOp::Minus
                        },
                        rhs: rhs.node,
                        allows_slash: false,
                        span,
                    }))
                    .span(span);
                }
                _ => return Ok(sum),
            }
        }
    }

    fn parse_calculation_arguments(
        parser: &mut P,
        max_args: Option<usize>,
        start: usize,
    ) -> SassResult<Vec<AstExpr<'a>>> {
        Self::parse_calculation_arguments_inner(parser, max_args, start, false)
    }

    fn parse_calculation_arguments_inner(
        parser: &mut P,
        max_args: Option<usize>,
        start: usize,
        skip_interpolation_check: bool,
    ) -> SassResult<Vec<AstExpr<'a>>> {
        parser.expect_char('(')?;
        let was_consuming_newlines = parser.is_consuming_newlines();
        parser.set_consume_newlines(true);
        if !skip_interpolation_check {
            if let Some(interpolation) =
                ValueParser::try_parse_calculation_interpolation(parser, start)?
            {
                parser.expect_char(')')?;
                parser.set_consume_newlines(was_consuming_newlines);
                return Ok(vec![interpolation]);
            }
        }

        parser.whitespace()?;
        let mut arguments = vec![ValueParser::parse_calculation_sum(parser)?.node];

        while (max_args.is_none() || arguments.len() < max_args.unwrap()) && parser.scan_char(',') {
            parser.whitespace()?;
            arguments.push(ValueParser::parse_calculation_sum(parser)?.node);
        }

        parser.expect_char_with_message(
            ')',
            if Some(arguments.len()) == max_args {
                r#""+", "-", "*", "/", or ")""#
            } else {
                r#""+", "-", "*", "/", ",", or ")""#
            },
        )?;
        parser.set_consume_newlines(was_consuming_newlines);

        Ok(arguments)
    }

    fn try_parse_calculation(
        parser: &mut P,
        name: &str,
        start: usize,
    ) -> SassResult<Option<Spanned<AstExpr<'a>>>> {
        Self::try_parse_calculation_inner(parser, name, start, false)
    }

    /// Builds a `Spanned<AstExpr::Calculation>`, arena-boxing the payload (per
    /// Plan 024's pattern) so the span field doesn't push `AstExpr` past its
    /// size guard. The span is computed once and shared between the outer
    /// `Spanned` wrapper and the inner node, so it survives being unwrapped
    /// into a bare `AstExpr` (e.g. inside `CalculationWithFallbackExpr` or as
    /// a nested arg) instead of collapsing to `self.empty_span` at eval time.
    fn make_calculation(
        parser: &mut P,
        name: CalculationName,
        args: Vec<AstExpr<'a>>,
        start: usize,
    ) -> Spanned<AstExpr<'a>> {
        let span = parser.toks_mut().span_from(start);
        let args = parser.arena().alloc_nodes(args);
        AstExpr::Calculation(
            parser
                .arena()
                .alloc_node(CalculationExpr { name, args, span }),
        )
        .span(span)
    }

    fn try_parse_calculation_inner(
        parser: &mut P,
        name: &str,
        start: usize,
        _in_calculation: bool,
    ) -> SassResult<Option<Spanned<AstExpr<'a>>>> {
        debug_assert!(parser.toks().next_char_is('('));

        // Position of the opening paren — also where an ordinary function-call
        // argument list would start, needed below to dual-parse shadowable names.
        let call_start = parser.toks().cursor();

        let calculation = match name {
            "calc" => {
                // calc() is parsed as a calculation if possible. When parsing
                // fails and the content contains dynamic elements (var(), env(),
                // $variables, or #{interpolation}), fall back to a normal
                // function call so those elements get evaluated. For purely
                // static content, propagate the calculation error.
                //
                // Skip the greedy interpolation check so expressions like
                // `100%/2 - #{$x}` are parsed structurally (allowing `100%/2`
                // to simplify to `50%`). The try/catch handles cases where
                // interpolation makes structured parsing impossible.
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments_inner(parser, Some(1), start, true) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Calc, args, start),
                    Err(e) => {
                        parser.toks_mut().set_cursor(before_args);
                        if Self::scan_for_dynamic_calc_content(parser) {
                            parser.toks_mut().set_cursor(before_args);
                            return Ok(None);
                        }
                        parser.toks_mut().set_cursor(before_args);
                        let (invocation, calculation_error) = match parser
                            .parse_argument_invocation(false, false)
                        {
                            Ok(invocation) => {
                                let space_separated_list =
                                    invocation.positional.iter().any(|expr| {
                                        let mut expr = expr;
                                        loop {
                                            match expr {
                                                AstExpr::List(list) => {
                                                    break list.separator == ListSeparator::Space
                                                        && list.elems.len() > 1;
                                                }
                                                AstExpr::Paren(inner) => expr = inner,
                                                _ => break false,
                                            }
                                        }
                                    });
                                let calculation_error = if space_separated_list
                                    || (invocation.positional.is_empty()
                                        && invocation.named.is_empty()
                                        && invocation.rest.is_none()
                                        && invocation.keyword_rest.is_none())
                                {
                                    None
                                } else {
                                    Some(e.raw())
                                };
                                (invocation, calculation_error)
                            }
                            Err(_) => {
                                parser.toks_mut().set_cursor(before_args);
                                parser.expect_char('(')?;
                                parser.whitespace()?;
                                if !parser.scan_char(')') {
                                    return Err(e);
                                }
                                (
                                    ArgumentInvocation::empty(parser.toks_mut().span_from(start)),
                                    None,
                                )
                            }
                        };
                        let calculation = Self::make_calculation(
                            parser,
                            CalculationName::Calc,
                            invocation.positional.to_vec(),
                            start,
                        );
                        return Ok(Some(Self::make_calculation_with_fallback(
                            parser,
                            name,
                            calculation,
                            invocation,
                            calculation_error,
                        )));
                    }
                }
            }
            "min" | "max" => {
                // min() and max() are parsed as calculations if possible, and otherwise
                // are parsed as normal Sass functions.
                let before_args = parser.toks().cursor();

                let args =
                    match ValueParser::parse_calculation_arguments_inner(parser, None, start, true)
                    {
                        Ok(args) => args,
                        Err(..) => {
                            parser.toks_mut().set_cursor(before_args);
                            return Ok(None);
                        }
                    };

                Self::make_calculation(
                    parser,
                    if name == "min" {
                        CalculationName::Min
                    } else {
                        CalculationName::Max
                    },
                    args,
                    start,
                )
            }
            "clamp" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, Some(3), start) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Clamp, args, start),
                    Err(e) => {
                        parser.toks_mut().set_cursor(before_args);
                        let (invocation, calculation_error) = match parser
                            .parse_argument_invocation(false, false)
                        {
                            Ok(invocation) => {
                                let empty_list_argument =
                                    invocation.positional.iter().any(|expr| {
                                        let mut expr = expr;
                                        loop {
                                            match expr {
                                                AstExpr::List(list) => break list.elems.is_empty(),
                                                AstExpr::Paren(inner) => expr = inner,
                                                _ => break false,
                                            }
                                        }
                                    });
                                let calculation_error = if empty_list_argument
                                    || (invocation.positional.is_empty()
                                        && invocation.named.is_empty()
                                        && invocation.rest.is_none()
                                        && invocation.keyword_rest.is_none())
                                {
                                    None
                                } else {
                                    Some(e.raw())
                                };
                                (invocation, calculation_error)
                            }
                            Err(_) => {
                                parser.toks_mut().set_cursor(before_args);
                                parser.expect_char('(')?;
                                parser.whitespace()?;
                                if !parser.scan_char(')') {
                                    return Err(e);
                                }
                                (
                                    ArgumentInvocation::empty(parser.toks_mut().span_from(start)),
                                    None,
                                )
                            }
                        };
                        let calculation = Self::make_calculation(
                            parser,
                            CalculationName::Clamp,
                            invocation.positional.to_vec(),
                            start,
                        );
                        return Ok(Some(Self::make_calculation_with_fallback(
                            parser,
                            name,
                            calculation,
                            invocation,
                            calculation_error,
                        )));
                    }
                }
            }
            "abs" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments_inner(parser, Some(1), start, true) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Abs, args, start),
                    Err(..) => {
                        parser.toks_mut().set_cursor(before_args);
                        return Ok(None);
                    }
                }
            }
            "acos" | "asin" | "atan" | "cos" | "exp" | "sign" | "sin" | "sqrt" | "tan" => {
                let calc_name = match name {
                    "acos" => CalculationName::Acos,
                    "asin" => CalculationName::Asin,
                    "atan" => CalculationName::Atan,
                    "cos" => CalculationName::Cos,
                    "exp" => CalculationName::Exp,
                    "sign" => CalculationName::Sign,
                    "sin" => CalculationName::Sin,
                    "sqrt" => CalculationName::Sqrt,
                    "tan" => CalculationName::Tan,
                    _ => unreachable!(),
                };
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, Some(1), start) {
                    Ok(args) => Self::make_calculation(parser, calc_name, args, start),
                    Err(e) => {
                        return Self::try_parse_calculation_error_fallback(
                            parser,
                            name,
                            calc_name,
                            start,
                            before_args,
                            e,
                        );
                    }
                }
            }
            "atan2" | "mod" | "rem" => {
                let calc_name = match name {
                    "atan2" => CalculationName::Atan2,
                    "mod" => CalculationName::Mod,
                    "rem" => CalculationName::Rem,
                    _ => unreachable!(),
                };
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, Some(2), start) {
                    Ok(args) => Self::make_calculation(parser, calc_name, args, start),
                    Err(e) => {
                        return Self::try_parse_calculation_error_fallback(
                            parser,
                            name,
                            calc_name,
                            start,
                            before_args,
                            e,
                        );
                    }
                }
            }
            "pow" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, Some(2), start) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Pow, args, start),
                    Err(e) => {
                        return Self::try_parse_calculation_error_fallback(
                            parser,
                            name,
                            CalculationName::Pow,
                            start,
                            before_args,
                            e,
                        );
                    }
                }
            }
            "log" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, Some(2), start) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Log, args, start),
                    Err(e) => {
                        return Self::try_parse_calculation_error_fallback(
                            parser,
                            name,
                            CalculationName::Log,
                            start,
                            before_args,
                            e,
                        );
                    }
                }
            }
            "hypot" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, None, start) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Hypot, args, start),
                    Err(e) => {
                        return Self::try_parse_calculation_error_fallback(
                            parser,
                            name,
                            CalculationName::Hypot,
                            start,
                            before_args,
                            e,
                        );
                    }
                }
            }
            "calc-size" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments(parser, Some(2), start) {
                    Ok(args) => {
                        Self::make_calculation(parser, CalculationName::CalcSize, args, start)
                    }
                    Err(e) => {
                        return Self::try_parse_calculation_error_fallback(
                            parser,
                            name,
                            CalculationName::CalcSize,
                            start,
                            before_args,
                            e,
                        );
                    }
                }
            }
            "round" => {
                let before_args = parser.toks().cursor();
                match ValueParser::parse_calculation_arguments_inner(parser, Some(3), start, true) {
                    Ok(args) => Self::make_calculation(parser, CalculationName::Round, args, start),
                    Err(..) => {
                        parser.toks_mut().set_cursor(before_args);
                        return Ok(None);
                    }
                }
            }
            _ => return Ok(None),
        };

        Self::try_parse_calculation_fallback(parser, name, call_start, calculation).map(Some)
    }

    /// If the calculation grammar rejects an argument, preserve the ordinary
    /// function-call parse so an unevaluated branch can still be parsed and a
    /// user-defined function can still shadow the calculation. When no user
    /// function exists, the calculation receives the ordinary positional
    /// arguments and reports the same evaluation-time arity diagnostics as
    /// dart-sass.
    fn try_parse_calculation_error_fallback(
        parser: &mut P,
        name: &str,
        calculation_name: CalculationName,
        start: usize,
        call_start: usize,
        error: Box<crate::error::SassError>,
    ) -> SassResult<Option<Spanned<AstExpr<'a>>>> {
        parser.toks_mut().set_cursor(call_start);
        let invocation = match parser.parse_argument_invocation(false, false) {
            Ok(invocation) => invocation,
            Err(_) => {
                parser.toks_mut().set_cursor(call_start);
                return Err(error);
            }
        };

        let calculation = Self::make_calculation(
            parser,
            calculation_name,
            invocation.positional.to_vec(),
            start,
        );
        let span = calculation.span;
        let calculation_error = if invocation
            .positional
            .iter()
            .any(Self::contains_calculation_modulo)
        {
            Some((
                "This operation can't be used in a calculation.".to_string(),
                span,
            ))
        } else if !invocation.named.is_empty() {
            Some((
                "Keyword arguments can't be used with calculations.".to_string(),
                span,
            ))
        } else if invocation.rest.is_some() || invocation.keyword_rest.is_some() {
            Some((
                "Rest arguments can't be used with calculations.".to_string(),
                span,
            ))
        } else {
            Self::calculation_arity_error(calculation_name, invocation.positional.len(), span)
        };

        Ok(Some(Self::make_calculation_with_fallback(
            parser,
            name,
            calculation,
            invocation,
            calculation_error,
        )))
    }

    fn contains_calculation_modulo(expr: &AstExpr<'a>) -> bool {
        match expr {
            AstExpr::BinaryOp(binary) => {
                binary.op == BinaryOp::Rem
                    || Self::contains_calculation_modulo(&binary.lhs)
                    || Self::contains_calculation_modulo(&binary.rhs)
            }
            AstExpr::Paren(inner) => Self::contains_calculation_modulo(inner),
            AstExpr::List(list) => list
                .elems
                .iter()
                .any(|element| Self::contains_calculation_modulo(&element.node)),
            _ => false,
        }
    }

    fn calculation_arity_error(
        name: CalculationName,
        args: usize,
        span: Span,
    ) -> Option<(String, Span)> {
        let (required, max) = match name {
            CalculationName::Acos
            | CalculationName::Asin
            | CalculationName::Atan
            | CalculationName::Cos
            | CalculationName::Exp
            | CalculationName::Sign
            | CalculationName::Sin
            | CalculationName::Sqrt
            | CalculationName::Tan => (1, Some(1)),
            CalculationName::Atan2
            | CalculationName::Mod
            | CalculationName::Pow
            | CalculationName::Rem => (2, Some(2)),
            CalculationName::Log | CalculationName::CalcSize => (1, Some(2)),
            CalculationName::Hypot => (1, None),
            _ => return None,
        };

        if args == 0 {
            Some(("Missing argument.".to_string(), span))
        } else if args < required {
            Some((
                format!("{required} arguments required, but only {args} were passed."),
                span,
            ))
        } else if max.is_some_and(|max| args > max) {
            let max = max.unwrap();
            Some((
                format!(
                    "Only {max} argument{} allowed, but {args} were passed.",
                    if max == 1 { "" } else { "s" }
                ),
                span,
            ))
        } else {
            None
        }
    }

    fn make_calculation_with_fallback(
        parser: &mut P,
        name: &str,
        calculation: Spanned<AstExpr<'a>>,
        invocation: ArgumentInvocation<'a>,
        calculation_error: Option<(String, Span)>,
    ) -> Spanned<AstExpr<'a>> {
        let span = calculation.span;
        AstExpr::CalculationWithFallback(
            parser.arena().alloc_node(CalculationWithFallbackExpr {
                name: Identifier::from(name),
                calculation: calculation.node,
                calculation_error: calculation_error
                    .map(|(message, span)| (&*parser.arena().alloc_str(&message), span)),
                invocation: parser.arena().alloc_node(invocation),
                span,
            }),
        )
        .span(span)
    }

    /// For CSS math function names other than calc/clamp, dart-sass lets a
    /// user-defined or module function of the same name shadow the calculation
    /// (checked at evaluation time, since lexical scope isn't known while
    /// parsing). Re-parse the same argument text as an ordinary function-call
    /// argument list and carry both parses in one node so the evaluator can pick
    /// the right one without reparsing. If the ordinary parse fails (calc-only
    /// grammar, e.g. `pi`/`infinity` keywords or a bare nested calc), no user
    /// function could have matched anyway, so just keep the calculation.
    fn try_parse_calculation_fallback(
        parser: &mut P,
        name: &str,
        call_start: usize,
        calculation: Spanned<AstExpr<'a>>,
    ) -> SassResult<Spanned<AstExpr<'a>>> {
        let after_calc = parser.toks().cursor();

        parser.toks_mut().set_cursor(call_start);
        let invocation = parser.parse_argument_invocation(false, false);
        parser.toks_mut().set_cursor(after_calc);

        let invocation = match invocation {
            Ok(invocation) => invocation,
            Err(_) => return Ok(calculation),
        };

        Ok(Self::make_calculation_with_fallback(
            parser,
            name,
            calculation,
            invocation,
            None,
        ))
    }

    fn reset_state(&mut self, parser: &mut P) -> SassResult<()> {
        self.comma_expressions = None;
        self.space_expressions = None;
        self.binary_operators = None;
        self.operands = None;
        self.ambiguous_unary = None;
        self.operand_bounds = None;
        parser.toks_mut().set_cursor(self.start);
        self.allow_slash = true;
        self.single_expression = Some(self.parse_single_expression(parser)?);
        self.single_expr_bounds = (self.start, parser.toks().cursor());

        Ok(())
    }
}

use std::{cell::Cell, path::Path};

use codemap::{Span, Spanned};

use crate::{
    arena::AstArena, ast::*, builtin::DISALLOWED_PLAIN_CSS_FUNCTION_NAMES, common::QuoteKind,
    deprecation::Deprecation, error::SassResult, lexer::Lexer, ContextFlags, Options, Token,
};

use super::{value::ValueParser, BaseParser, StylesheetParser};

pub(crate) struct CssParser<'a> {
    pub toks: Lexer,
    pub path: &'a Path,
    pub empty_span: Span,
    pub flags: ContextFlags,
    pub options: &'a Options<'a>,
    pub arena: &'a bumpalo::Bump,
    pub recursion_depth: Cell<usize>,
    pub parse_time_warnings: Vec<(Deprecation, Span, String)>,
}

impl<'a> BaseParser for CssParser<'a> {
    fn toks(&self) -> &Lexer {
        &self.toks
    }

    fn toks_mut(&mut self) -> &mut Lexer {
        &mut self.toks
    }

    fn skip_silent_comment(&mut self) -> SassResult<()> {
        Err((
            "Silent comments aren't allowed in plain CSS.",
            self.toks.current_span(),
        )
            .into())
    }

    fn scan_comment(&mut self) -> SassResult<bool> {
        if !matches!(self.toks().peek(), Some(Token { kind: '/', .. })) {
            return Ok(false);
        }

        // In plain CSS, `//` is NOT a comment — only `/* */` is
        Ok(match self.toks().peek_n(1) {
            Some(Token { kind: '*', .. }) => {
                self.skip_loud_comment()?;
                true
            }
            _ => false,
        })
    }
}

impl<'a> StylesheetParser<'a> for CssParser<'a> {
    fn is_plain_css(&self) -> bool {
        true
    }

    fn is_indented(&self) -> bool {
        false
    }

    fn path(&self) -> &'a Path {
        self.path
    }

    fn options(&self) -> &Options<'_> {
        self.options
    }

    fn flags(&self) -> &ContextFlags {
        &self.flags
    }

    fn flags_mut(&mut self) -> &mut ContextFlags {
        &mut self.flags
    }

    fn current_indentation(&self) -> usize {
        0
    }

    fn empty_span(&self) -> Span {
        self.empty_span
    }

    fn arena(&self) -> &'a bumpalo::Bump {
        self.arena
    }

    fn recursion_depth(&self) -> &Cell<usize> {
        &self.recursion_depth
    }

    fn parse_time_warnings_mut(&mut self) -> &mut Vec<(Deprecation, Span, String)> {
        &mut self.parse_time_warnings
    }

    const IDENTIFIER_LIKE: Option<fn(&mut Self) -> SassResult<Spanned<AstExpr<'a>>>> =
        Some(Self::parse_identifier_like);

    fn parse_at_rule(
        &mut self,
        _child: fn(&mut Self) -> SassResult<AstStmt<'a>>,
    ) -> SassResult<AstStmt<'a>> {
        let start = self.toks.cursor();

        self.expect_char('@')?;
        let name = self.parse_interpolated_identifier()?;
        self.whitespace()?;

        match name.as_plain() {
            Some("at-root") | Some("content") | Some("debug") | Some("each") | Some("error")
            | Some("extend") | Some("for") | Some("if") | Some("include") | Some("mixin")
            | Some("return") | Some("warn") | Some("while") => {
                self.almost_any_value(false)?;
                Err((
                    "This at-rule isn't allowed in plain CSS.",
                    self.toks.span_from(start),
                )
                    .into())
            }
            Some("function") => {
                // CSS @function --name() is allowed in plain CSS
                if self.toks.next_char_is('-') {
                    self.unknown_at_rule(name, start)
                } else {
                    self.almost_any_value(false)?;
                    Err((
                        "This at-rule isn't allowed in plain CSS.",
                        self.toks.span_from(start),
                    )
                        .into())
                }
            }
            Some("import") => self.parse_css_import_rule(start),
            Some("media") => self.parse_media_rule(start),
            Some("-moz-document") => self.unknown_at_rule(name, start),
            Some("supports") => self.parse_supports_rule(start),
            _ => self.unknown_at_rule(name, start),
        }
    }
}

impl<'a> CssParser<'a> {
    pub fn new(
        toks: Lexer,
        options: &'a Options<'a>,
        empty_span: Span,
        file_name: &'a Path,
        arena: &'a bumpalo::Bump,
    ) -> Self {
        CssParser {
            toks,
            path: file_name,
            empty_span,
            flags: ContextFlags::empty(),
            options,
            arena,
            recursion_depth: Cell::new(0),
            parse_time_warnings: Vec::new(),
        }
    }

    fn parse_css_import_rule(&mut self, _start: usize) -> SassResult<AstStmt<'a>> {
        let url_start = self.toks.cursor();

        let url = if self.toks.next_char_is('u') || self.toks.next_char_is('U') {
            self.parse_dynamic_url()?
                .span(self.toks.span_from(url_start))
        } else {
            let string = self.parse_interpolated_string()?;
            AstExpr::String(
                StringExpr(
                    string.node.as_interpolation(true, None, self.arena()),
                    QuoteKind::None,
                ),
                string.span,
            )
            .span(string.span)
        };

        self.whitespace()?;
        let modifiers = self.try_import_modifiers()?.map(|m| m.finish(self.arena()));
        self.expect_statement_separator(Some("@import rule"))?;

        let import = AstImport::Plain(AstPlainCssImport {
            url: InterpolationBuilder::new_with_expr(url).finish(self.arena()),
            modifiers,
            span: self.toks.span_from(url_start),
        });

        Ok(AstStmt::ImportRule(AstImportRule {
            imports: self.arena().alloc_nodes([import]),
        }))
    }

    fn parse_identifier_like(&mut self) -> SassResult<Spanned<AstExpr<'a>>> {
        let start = self.toks.cursor();
        let identifier = self.parse_interpolated_identifier()?;
        let plain = identifier.as_plain().unwrap();

        let lower = plain.to_ascii_lowercase();

        // Try CSS if() syntax first (before special function check)
        if lower == "if" && self.toks().next_char_is('(') {
            if let Some(css_if) = super::css_if::try_parse_css_if(self, start)? {
                return Ok(css_if);
            }
        }

        if let Some(special_fn) =
            ValueParser::try_parse_special_function(self, &lower, plain, start)?
        {
            return Ok(special_fn);
        }

        let before_args = self.toks.cursor();

        if !self.scan_char('(') {
            let span = self.toks.span_from(start);
            return Ok(AstExpr::String(
                StringExpr(identifier.finish(self.arena()), QuoteKind::None),
                span,
            )
            .span(span));
        }

        let allow_empty_second_arg = lower == "var";

        let mut arguments = Vec::new();

        if !self.scan_char(')') {
            loop {
                self.whitespace()?;

                let arg_start = self.toks.cursor();
                if allow_empty_second_arg && arguments.len() == 1 && self.toks.next_char_is(')') {
                    arguments.push(AstExpr::String(
                        StringExpr(
                            InterpolationBuilder::new_plain(String::new()).finish(self.arena()),
                            QuoteKind::None,
                        ),
                        self.toks.span_from(arg_start),
                    ));
                    break;
                }

                arguments.push(self.parse_expression_until_comma(true)?.node);
                self.whitespace()?;
                if !self.scan_char(',') {
                    break;
                }
            }
            self.expect_char(')')?;
        }

        let span = self.toks.span_from(start);

        if DISALLOWED_PLAIN_CSS_FUNCTION_NAMES.contains(plain) {
            return Err(("This function isn't allowed in plain CSS.", span).into());
        }

        Ok(
            AstExpr::InterpolatedFunction(self.arena.alloc_node(InterpolatedFunction {
                name: identifier.finish(self.arena()),
                arguments: ArgumentInvocation {
                    positional: self.arena.alloc_nodes(arguments),
                    named: &[],
                    rest: None,
                    keyword_rest: None,
                    span: self.toks.span_from(before_args),
                    // Plain-CSS invocations never bind Sass variables.
                    positional_spans: &[],
                    named_spans: &[],
                    rest_span: None,
                    keyword_rest_span: None,
                },
                span,
            }))
            .span(span),
        )
    }
}

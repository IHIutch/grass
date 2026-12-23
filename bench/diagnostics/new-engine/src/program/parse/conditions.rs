//! What stands before the block of `@media` and `@supports`, and after the URL
//! of a plain CSS `@import`. All of it becomes a template in the form that
//! Sass prints.

use super::expr::{Raw, Within};
use super::Parser;
use crate::program::ast::*;
use crate::values::builtins::BUILTINS;
use crate::values::*;

/// What the outermost part of a `@supports` condition is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Supports {
    /// `(name: value)`, with its parentheses.
    Declaration,
    /// `a and b` or `a or b`.
    Joined(&'static str),
    Not,
    /// A function, an interpolation, or unknown text in parentheses.
    Other,
}

impl<'a> Parser<'_, 'a> {
    pub(super) fn word(&mut self, parts: &mut Vec<u32>, text: &'static str) {
        parts.push(self.v.intern_static(text));
    }

    /// Adds a name with interpolation. Returns it if it has none.
    fn name(&mut self, parts: &mut Vec<u32>) -> R<Option<&'a str>> {
        let t = self.interp_ident(false)?;
        let name = self.ast.parts(t);
        parts.extend_from_slice(name);
        Ok((t.len == 1 && name[0] & EXPR == 0).then(|| self.v.text(name[0])))
    }

    // ---- @media ---------------------------------------------------------

    pub(super) fn media_condition(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        self.media_queries(&mut parts)?;
        Ok(self.tpl_of(parts))
    }

    /// Media queries as text whose parenthesised features are expressions.
    fn media_queries(&mut self, parts: &mut Vec<u32>) -> R<()> {
        loop {
            self.ws()?;
            self.media_query(parts)?;
            self.ws()?;
            if self.peek() != b',' {
                return Ok(());
            }
            self.at += 1;
            self.word(parts, ", ");
        }
    }

    fn media_query(&mut self, parts: &mut Vec<u32>) -> R<()> {
        if self.peek() == b'(' {
            self.media_in_parens(parts)?;
            self.ws()?;
            return self.media_joined(parts);
        }
        if !self.starts_interp_ident() {
            return self.no_ident();
        }
        let first = self.name(parts)?;
        if first.is_some_and(|name| name.eq_ignore_ascii_case("not")) {
            self.some_ws()?;
            if !self.starts_interp_ident() {
                parts.pop();
                self.word(parts, "not ");
                return self.media_feature(parts);
            }
        }
        self.ws()?;
        if !self.starts_interp_ident() {
            return Ok(());
        }
        self.word(parts, " ");
        let mark = parts.len();
        if self.name(parts)?.is_some_and(|name| name.eq_ignore_ascii_case("and")) {
            // Dart Sass prints two spaces here.
            parts.truncate(mark);
        } else {
            self.ws()?;
            if !self.scan_word("and") {
                return Ok(());
            }
        }
        self.some_ws()?;
        self.word(parts, " and ");
        if self.scan_word("not") {
            self.some_ws()?;
            self.word(parts, "not ");
            return self.media_feature(parts);
        }
        self.media_logic(parts, "and")
    }

    /// The rest of `(a) and (b) and ...`, or of the same with `or`, if any.
    fn media_joined(&mut self, parts: &mut Vec<u32>) -> R<()> {
        for (word, text) in [("and", " and "), ("or", " or ")] {
            if self.scan_word(word) {
                self.word(parts, text);
                self.some_ws()?;
                return self.media_logic(parts, word);
            }
        }
        Ok(())
    }

    /// Conditions joined with `word`, after the first `word`.
    fn media_logic(&mut self, parts: &mut Vec<u32>, word: &'static str) -> R<()> {
        // Dart Sass lets newlines end this even in parentheses.
        self.with_line(true, |p| p.media_operands(parts, word))
    }

    fn media_operands(&mut self, parts: &mut Vec<u32>, word: &'static str) -> R<()> {
        loop {
            self.media_feature(parts)?;
            self.ws()?;
            if !self.scan_word(word) {
                return Ok(());
            }
            self.some_ws()?;
            for text in [" ", word, " "] {
                self.word(parts, text);
            }
        }
    }

    /// A condition in parentheses or an interpolation.
    fn media_feature(&mut self, parts: &mut Vec<u32>) -> R<()> {
        if self.peek() == b'#' && self.peek_at(1) == b'{' {
            let e = self.interpolation()?;
            parts.push(e);
            return Ok(());
        }
        self.media_in_parens(parts)
    }

    fn media_in_parens(&mut self, parts: &mut Vec<u32>) -> R<()> {
        if self.peek() != b'(' {
            return self.err("expected media condition in parentheses.");
        }
        self.at += 1;
        self.word(parts, "(");
        self.with_line(false, |p| p.media_inside(parts))?;
        self.word(parts, ")");
        Ok(())
    }

    fn media_inside(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.ws()?;
        if self.peek() == b'(' {
            self.media_in_parens(parts)?;
            self.ws()?;
            self.media_joined(parts)?;
        } else if self.scan_word("not") {
            self.some_ws()?;
            self.word(parts, "not ");
            self.media_feature(parts)?;
        } else {
            self.media_comparison(parts)?;
        }
        self.ws()?;
        self.expect(b')')
    }

    /// `name`, `name: value`, `name < value` or `value < name < value`.
    fn media_comparison(&mut self, parts: &mut Vec<u32>) -> R<()> {
        let e = self.space_list(Within::Media)?;
        parts.push(e | EXPR);
        self.ws()?;
        if self.peek() == b':' {
            self.at += 1;
            self.ws()?;
            self.word(parts, ": ");
            let e = self.expression()?;
            parts.push(e | EXPR);
            return Ok(());
        }
        let first = self.peek();
        for round in 0..2 {
            let c = self.peek();
            let more = if round == 0 { matches!(c, b'<' | b'>' | b'=') } else { first != b'=' && c == first };
            if !more {
                break;
            }
            let from = self.at;
            self.at += 1;
            if c != b'=' && self.peek() == b'=' {
                self.at += 1;
            }
            let op = format!(" {} ", &self.src[from..self.at]);
            parts.push(self.v.intern(&op));
            self.ws()?;
            let e = self.space_list(Within::Media)?;
            parts.push(e | EXPR);
            self.ws()?;
        }
        Ok(())
    }

    // ---- @supports ------------------------------------------------------

    pub(super) fn supports_condition(&mut self) -> R<Tpl> {
        let (_, parts) = self.supports()?;
        Ok(self.tpl_of(parts))
    }

    /// `not a`, `a and b and ...`, `a or b or ...` or just `a`.
    fn supports(&mut self) -> R<(Supports, Vec<u32>)> {
        if self.scan_word("not") {
            return self.supports_not();
        }
        let first = self.supports_in_parens()?;
        self.supports_joined(first)
    }

    fn supports_not(&mut self) -> R<(Supports, Vec<u32>)> {
        self.ws()?;
        let operand = self.supports_in_parens()?;
        let mut parts = self.vec();
        self.word(&mut parts, "not ");
        self.supports_operand(&mut parts, operand, Supports::Not);
        Ok((Supports::Not, parts))
    }

    /// The rest of a condition that starts with `left`.
    fn supports_joined(&mut self, mut left: (Supports, Vec<u32>)) -> R<(Supports, Vec<u32>)> {
        self.ws()?;
        let mut joined = None;
        while self.starts_ident() {
            let word = match joined {
                None if self.scan_word("or") => "or",
                None if self.scan_word("and") => "and",
                Some(word) if self.scan_word(word) => word,
                _ => {
                    self.expect_word(joined.unwrap_or("and"))?;
                    return self.todo("this @supports condition");
                }
            };
            joined = Some(word);
            self.ws()?;
            let right = self.supports_in_parens()?;
            let kind = Supports::Joined(word);
            let mut parts = self.vec();
            self.supports_operand(&mut parts, left, kind);
            for text in [" ", word, " "] {
                self.word(&mut parts, text);
            }
            self.supports_operand(&mut parts, right, kind);
            left = (kind, parts);
            self.ws()?;
        }
        Ok(left)
    }

    /// Adds a part of a condition of another kind, in parentheses if it needs
    /// them. Those in the source don't count.
    fn supports_operand(&mut self, parts: &mut Vec<u32>, operand: (Supports, Vec<u32>), inside: Supports) {
        let (kind, mut text) = operand;
        let parens = match kind {
            Supports::Not => true,
            Supports::Joined(_) => kind != inside,
            Supports::Declaration | Supports::Other => false,
        };
        if parens {
            self.word(parts, "(");
        }
        parts.append(&mut text);
        self.pool.push(text);
        if parens {
            self.word(parts, ")");
        }
    }

    fn supports_in_parens(&mut self) -> R<(Supports, Vec<u32>)> {
        let mut parts = self.vec();
        if self.starts_interp_ident() {
            let start = self.at;
            let name = self.name(&mut parts)?;
            if name.is_some_and(|name| name.eq_ignore_ascii_case("not")) {
                return self.err_from("\"not\" is not a valid identifier here.", start);
            }
            if self.peek() == b'(' {
                self.any_arguments(&mut parts)?;
            } else if parts.len() != 1 || parts[0] & EXPR == 0 {
                return self.err_from("Expected @supports condition.", start);
            }
            return Ok((Supports::Other, parts));
        }
        self.expect(b'(')?;
        self.with_line(false, |p| p.supports_inside(parts))
    }

    /// The rest of a condition in parentheses.
    fn supports_inside(&mut self, parts: Vec<u32>) -> R<(Supports, Vec<u32>)> {
        self.ws()?;
        let condition = if self.scan_word("not") {
            let condition = self.supports_not()?;
            // Dart Sass allows no space here.
            if self.peek() != b')' {
                return self.err("expected \")\".");
            }
            condition
        } else if self.peek() == b'(' {
            self.supports()?
        } else {
            return self.supports_declaration(parts, true);
        };
        self.pool.push(parts);
        self.ws()?;
        self.expect(b')')?;
        Ok(condition)
    }

    /// `name: value)`, after the parenthesis. If `general`, it may also be
    /// text without a meaning, or a condition that starts with interpolation.
    fn supports_declaration(&mut self, mut parts: Vec<u32>, general: bool) -> R<(Supports, Vec<u32>)> {
        let from = self.at;
        let calls = self.ast.calls.len();
        let Ok(name) = self.expression() else {
            return self.todo("this @supports condition");
        };
        self.ws()?;
        if self.peek() != b':' {
            if !general {
                return self.err("expected \":\".");
            }
            self.at = from;
            return self.supports_anything(parts);
        }
        self.at += 1;
        self.word(&mut parts, "(");
        parts.push(self.css(name));
        if self.s[from..].starts_with(b"--") {
            self.word(&mut parts, ":");
            let from = self.at;
            let mut value = self.vec();
            self.with_line(true, |p| p.any_value(&mut value))?;
            if self.at == from {
                return self.err("Expected token.");
            }
            self.unquoted(&mut parts, value);
        } else {
            self.ws()?;
            self.word(&mut parts, ": ");
            let e = self.expression()?;
            // Calculations must keep their form.
            if self.ast.calls[calls..].iter().any(|c| {
                BUILTINS.get(c.sym.wrapping_sub(FIRST_NAME) as usize).is_some_and(|b| b.calc.is_some())
            }) {
                return self.todo("this @supports condition");
            }
            parts.push(self.css(e));
            self.ws()?;
        }
        self.expect(b')')?;
        self.word(&mut parts, ")");
        Ok((Supports::Declaration, parts))
    }

    /// `#{a} and b)`, or a name and any text, after the parenthesis.
    fn supports_anything(&mut self, mut parts: Vec<u32>) -> R<(Supports, Vec<u32>)> {
        if !self.starts_interp_ident() {
            return self.no_ident();
        }
        self.name(&mut parts)?;
        if parts.len() == 1 && parts[0] & EXPR != 0 {
            let back = self.at;
            self.ws()?;
            if self.at_word("and") || self.at_word("or") {
                let condition = self.supports_joined((Supports::Other, parts))?;
                self.expect(b')')?;
                return Ok(condition);
            }
            if self.starts_ident() {
                self.at = back;
            }
        }
        let open = self.v.intern_static("(");
        parts.insert(0, open);
        let mut value = self.raw_value(Raw::BeforeColon)?;
        parts.append(&mut value);
        self.pool.push(value);
        if self.peek() == b':' {
            return self.todo("this @supports condition");
        }
        self.expect(b')')?;
        self.word(&mut parts, ")");
        Ok((Supports::Other, parts))
    }

    // ---- @at-root -------------------------------------------------------

    /// `(name: value)`. Which names there are is checked when it runs.
    pub(super) fn at_root_query(&mut self) -> R<Tpl> {
        self.with_line(false, |p| p.at_root_in_parens())
    }

    fn at_root_in_parens(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        self.expect(b'(')?;
        self.word(&mut parts, "(");
        self.ws()?;
        let e = self.expression()?;
        parts.push(e | EXPR);
        self.ws()?;
        if self.peek() == b':' {
            self.at += 1;
            self.ws()?;
            self.word(&mut parts, ": ");
            let e = self.expression()?;
            parts.push(e | EXPR);
            self.ws()?;
        }
        self.expect(b')')?;
        self.word(&mut parts, ")");
        Ok(self.tpl_of(parts))
    }

    // ---- @import --------------------------------------------------------

    /// Adds what follows the URL of an `@import`. Reports whether there is
    /// anything.
    pub(super) fn import_modifiers(&mut self, parts: &mut Vec<u32>) -> R<bool> {
        let mut any = false;
        loop {
            if self.starts_interp_ident() {
                any = true;
                self.word(parts, " ");
                let name = self.name(parts)?.map(str::to_ascii_lowercase);
                if self.peek() == b'(' && name.as_deref() != Some("and") {
                    if name.as_deref() == Some("supports") {
                        self.import_supports(parts)?;
                    } else {
                        self.any_arguments(parts)?;
                    }
                    self.ws()?;
                    continue;
                }
                self.ws()?;
                if self.peek() != b',' {
                    continue;
                }
                self.at += 1;
                self.word(parts, ", ");
            } else if self.peek() == b'(' {
                self.word(parts, " ");
            } else {
                return Ok(any);
            }
            self.media_queries(parts)?;
            return Ok(true);
        }
    }

    /// The argument of `supports()` with its parentheses.
    fn import_supports(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.with_line(false, |p| p.supports_in_import(parts))
    }

    fn supports_in_import(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.expect(b'(')?;
        self.ws()?;
        let (kind, text) = if self.scan_word("not") {
            self.supports_not()?
        } else if self.peek() == b'(' {
            self.supports()?
        } else {
            let from = self.at;
            let mut function = self.vec();
            if self.starts_interp_ident() {
                self.name(&mut function)?;
            }
            if self.at > from && self.peek() == b'(' {
                self.any_arguments(&mut function)?;
                (Supports::Other, function)
            } else {
                function.clear();
                self.pool.push(function);
                self.at = from;
                // This takes the closing parenthesis too.
                let empty = self.vec();
                let (_, text) = self.supports_declaration(empty, false)?;
                self.unquoted(parts, text);
                return Ok(());
            }
        };
        self.expect(b')')?;
        // A declaration comes with its own.
        let parens = kind != Supports::Declaration;
        if parens {
            self.word(parts, "(");
        }
        self.unquoted(parts, text);
        if parens {
            self.word(parts, ")");
        }
        Ok(())
    }

    /// An expression as a part of a text, printed as CSS.
    fn css(&mut self, e: u32) -> u32 {
        let css = self.push(Expr::Css(e));
        self.ast.expr_spans[css as usize] = self.ast.outer_span(e);
        css | EXPR
    }

    /// Adds text that prints as an unquoted string does, so with a space for
    /// each line break.
    fn unquoted(&mut self, parts: &mut Vec<u32>, text: Vec<u32>) {
        let text = self.tpl_of(text);
        parts.push(self.push(Expr::Text(false, text)) | EXPR);
    }

    // ---- any CSS --------------------------------------------------------

    /// `(...)` with anything in it.
    fn any_arguments(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.expect(b'(')?;
        self.word(parts, "(");
        self.with_line(false, |p| p.any_value(parts))?;
        self.expect(b')')?;
        self.word(parts, ")");
        Ok(())
    }

    /// Anything up to a closing bracket.
    fn any_value(&mut self, parts: &mut Vec<u32>) -> R<()> {
        let mut value = self.raw_value(Raw::Parens)?;
        parts.append(&mut value);
        self.pool.push(value);
        Ok(())
    }
}

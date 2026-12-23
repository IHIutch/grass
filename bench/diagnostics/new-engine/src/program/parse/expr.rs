//! Expressions, and text with expressions in it.

use super::cursor::*;
use super::{ANY, Local, LocalCallable, Name, Parser, Waiting};
use crate::program::ast::*;
use crate::values::deprecated::{Deprecation, successor};
use crate::values::sass_modules::{behaves_as, builtin_function, builtin_variable};
use crate::values::*;
use crate::vars::{Member, NsRef};

/// What `raw_value` reads.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Raw {
    /// The value of a custom property, up to a semicolon. It keeps `//`.
    Property,
    /// What stands between an unknown at-rule and its block.
    AtRule,
    /// Anything in parentheses.
    Parens,
    /// The same up to a colon.
    BeforeColon,
    /// The arguments of a filter. It is an expression, so its names are written
    /// in their usual form.
    Filter,
    /// The arguments of a condition of `if()`: the same with semicolons.
    Condition,
}

/// Where an expression is, which decides what ends it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Within {
    Anything,
    /// `@for`, where `to` and `through` end it.
    For,
    /// One side of a comparison in a media feature.
    Media,
    /// An argument of a function, which may have the operator `=`.
    Argument,
}

impl<'a> Parser<'_, 'a> {
    // ---- templates ------------------------------------------------------

    pub(super) fn tpl(&mut self, parts: &[u32]) -> Tpl {
        let start = self.ast.extra.len() as u32;
        self.ast.extra.extend_from_slice(parts);
        Tpl { start, len: parts.len() as u32 }
    }

    /// An empty list from the pool.
    pub(super) fn vec(&mut self) -> Vec<u32> {
        self.pool.pop().unwrap_or_else(|| Vec::with_capacity(16))
    }

    /// Stores a list from the pool as a template and gives it back.
    pub(super) fn tpl_of(&mut self, mut parts: Vec<u32>) -> Tpl {
        let t = self.tpl(&parts);
        parts.clear();
        self.pool.push(parts);
        t
    }

    pub(super) fn part(&mut self, parts: &mut Vec<u32>, from: usize, to: usize) {
        if to > from {
            let id = self.v.intern_static(&self.src[from..to]);
            parts.push(id);
        }
    }

    /// At `#{`: parses to the matching brace.
    pub(super) fn interpolation(&mut self) -> R<u32> {
        let start = self.at;
        self.at += 2;
        self.matched = (start, self.at);
        let calc = std::mem::replace(&mut self.in_calc, false);
        let line = std::mem::replace(&mut self.indent.line, false);
        self.ws()?;
        let e = self.expression()?;
        self.in_calc = calc;
        self.expect(b'}')?;
        self.indent.line = line;
        if self.plain {
            return self.err_from("Interpolation isn't allowed in plain CSS.", start);
        }
        Ok(e | EXPR)
    }

    /// A name that may have interpolation.
    pub(super) fn interp_ident(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        loop {
            let from = self.at;
            self.at += name_len(&self.s[from..]);
            if self.peek() == b'\\' {
                self.at = from;
                let name = self.escaped_name(parts.is_empty())?;
                parts.push(name);
            } else {
                self.part(&mut parts, from, self.at);
            }
            if self.peek() != b'#' || self.peek_at(1) != b'{' {
                break;
            }
            let e = self.interpolation()?;
            parts.push(e);
        }
        if parts.is_empty() {
            return self.no_ident();
        }
        Ok(self.tpl_of(parts))
    }

    /// The value of an unknown at-rule.
    pub(super) fn raw_at_rule(&mut self) -> R<Tpl> {
        let parts = self.raw_value(Raw::AtRule)?;
        Ok(self.tpl_of(parts))
    }

    /// The selector of a rule, up to its block or `!`. In the indented syntax
    /// it goes on after a comma at the end of a line, but what `@extend` extends
    /// does not.
    pub(super) fn raw_selector(&mut self, of_rule: bool) -> R<Tpl> {
        let line = self.indent.line;
        let mut parts = self.vec();
        let mut from = self.at;
        let mut brackets: Vec<u8> = Vec::new();
        loop {
            match self.peek() {
                0 | b'{' | b'}' | b';' | b'!' => break,
                c if line && brackets.is_empty() && is_newline(c) => {
                    if !of_rule || !self.selector_goes_on(&parts, from) {
                        break;
                    }
                    self.at += 1;
                }
                c @ (b'(' | b'[') => {
                    brackets.push(if c == b'(' { b')' } else { b']' });
                    self.at += 1;
                }
                c @ (b')' | b']') => {
                    let Some(closing) = brackets.pop() else {
                        return self.err(&format!("Unexpected \"{}\".", c as char));
                    };
                    self.expect(closing)?;
                }
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(&mut parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                b'/' if self.peek_at(1) == b'/' || self.peek_at(1) == b'*' && line => {
                    self.part(&mut parts, from, self.at);
                    self.comment()?;
                    from = self.at;
                }
                b'/' if matches!(self.peek_at(1), b'*' | b'/') => self.comment()?,
                b'"' | b'\'' => {
                    self.part(&mut parts, from, self.at);
                    self.raw_string(&mut parts)?;
                    from = self.at;
                }
                b'\\' => match escaped(self.src, self.at) {
                    Some((_, end)) => self.at = end,
                    None => return self.err_at("Expected escape sequence.", self.at + 1, self.at + 1),
                },
                _ => {
                    let rest = &self.s[self.at + 1..];
                    let plain = |&c: &u8| !(stops_raw(c) || line && is_newline(c));
                    self.at += 1 + rest.iter().position(|c| !plain(c)).unwrap_or(rest.len());
                }
            }
        }
        let mut to = self.at;
        while to > from && is_space(self.s[to - 1]) {
            to -= 1;
        }
        self.part(&mut parts, from, to);
        Ok(self.tpl_of(parts))
    }

    /// A string copied as written, quotes and escapes included.
    pub(super) fn raw_string(&mut self, parts: &mut Vec<u32>) -> R<()> {
        let quote = self.peek();
        let mut from = self.at;
        self.at += 1;
        loop {
            match self.peek() {
                c if c == quote => {
                    self.at += 1;
                    self.part(parts, from, self.at);
                    return Ok(());
                }
                0 | b'\n' | b'\r' | 0x0c => return self.unclosed(quote),
                b'\\' => self.at += 2,
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                _ => self.at += 1,
            }
        }
    }

    // ---- expressions ----------------------------------------------------

    #[inline]
    pub(super) fn push(&mut self, e: Expr) -> u32 {
        self.ast.exprs.push(e);
        self.ast.expr_spans.push(Span(0, 0));
        self.ast.exprs.len() as u32 - 1
    }

    /// Notes where an expression is.
    #[inline]
    pub(super) fn is_at(&mut self, e: u32, start: usize, end: usize) {
        self.ast.expr_spans[e as usize] = self.span(start, end);
    }

    pub(super) fn lit(&mut self, v: V) -> u32 {
        self.ast.lits.push(v);
        let id = self.ast.lits.len() as u32 - 1;
        self.push(Expr::Lit(id))
    }

    /// A comma list, space list or single expression.
    pub(super) fn expression(&mut self) -> R<u32> {
        self.expression_in(Within::Anything)
    }

    pub(super) fn expression_in(&mut self, within: Within) -> R<u32> {
        let (start, slashes, notices, parens) = (self.at, self.paren_slashes, self.notices.len(), self.in_parens);
        let mut first = self.space_list(within)?;
        if self.peek() != b',' {
            return Ok(first);
        }
        if self.separates(start, slashes, notices, self.operators) {
            first = self.space_list(within)?;
        }
        let mut items = self.vec();
        items.push(first);
        while self.peek() == b',' {
            self.at += 1;
            self.ws()?;
            if !self.starts_expression() {
                break;
            }
            // Here even `+1` has an operator before a number.
            self.lone_plus = self.peek() == b'+';
            items.push(self.space_list(within)?);
        }
        self.in_parens = parens;
        let e = self.list(items, Sep::Comma, false);
        self.bare_list = e;
        self.is_at(e, start, self.at);
        Ok(e)
    }

    /// In a list, `/` separates even inside parentheses. After another operator
    /// it is too late for that. Goes back to `start` to read the first item
    /// again if it had one.
    fn separates(&mut self, start: usize, slashes: u32, notices: usize, operators: u32) -> bool {
        let again = std::mem::take(&mut self.in_parens) && operators <= 1 && self.paren_slashes != slashes;
        if again {
            self.at = start;
            self.notices.truncate(notices);
        }
        again
    }

    /// Everything up to a comma.
    pub(super) fn space_expression(&mut self) -> R<u32> {
        self.space_list(Within::Anything)
    }

    fn list(&mut self, items: Vec<u32>, sep: Sep, brackets: bool) -> u32 {
        let t = self.tpl_of(items);
        self.ast.lists.push(ListExpr { start: t.start, len: t.len, sep, brackets });
        self.push(Expr::List(self.ast.lists.len() as u32 - 1))
    }

    /// Fails because a string has no end.
    #[cold]
    pub(super) fn unclosed<T>(&self, quote: u8) -> R<T> {
        self.err(&format!("Expected {}.", quote as char))
    }

    pub(super) fn space_list(&mut self, within: Within) -> R<u32> {
        self.depth += 1;
        if self.depth > super::MOST_LEVELS {
            return self.todo("nesting this deep");
        }
        let (start, slashes, notices) = (self.at, self.paren_slashes, self.notices.len());
        self.operators = 0;
        let list = self.space_items(within, start, slashes, notices);
        self.depth -= 1;
        list
    }

    fn space_items(&mut self, within: Within, start: usize, slashes: u32, notices: usize) -> R<u32> {
        let mut first = self.binary(0, within)?;
        if ends_value(self.peek()) {
            return Ok(first);
        }
        let operators = self.operators;
        let mut items = Vec::new();
        loop {
            self.ws()?;
            if !self.starts_expression() || within == Within::For {
                break;
            }
            if items.is_empty() {
                if self.separates(start, slashes, notices, operators) {
                    first = self.binary(0, within)?;
                    self.ws()?;
                }
                items = self.vec();
                items.push(first);
            }
            items.push(self.binary(0, within)?);
        }
        self.operators = operators;
        if items.is_empty() {
            Ok(first)
        } else {
            let e = self.list(items, Sep::Space, false);
            self.bare_list = e;
            self.is_at(e, start, self.operand_end);
            Ok(e)
        }
    }

    pub(super) fn at_word(&self, word: &str) -> bool {
        self.word_len(word).is_some()
    }

    /// Binary operators by precedence climbing.
    fn binary(&mut self, min: u8, within: Within) -> R<u32> {
        let start = self.at;
        let mut left = self.unary()?;
        if ends_value(self.peek()) {
            return Ok(left);
        }
        let mut left_slash = self.slash_operand(left);
        loop {
            let (after, left_end) = (self.at, self.operand_end);
            self.ws()?;
            let spaced = self.at > after;
            let (level, len) = match self.peek() {
                b'=' if self.peek_at(1) == b'=' => (4, 2),
                b'!' if self.peek_at(1) == b'=' => (4, 2),
                b'<' | b'>' if within != Within::Media => (5, 1 + usize::from(self.peek_at(1) == b'=')),
                b'+' => (6, 1),
                b'-' => {
                    let next = self.peek_at(1);
                    let number = next.is_ascii_digit() || next == b'.';
                    if number && spaced || self.starts_interp_ident() { (0, 0) } else { (6, 1) }
                }
                b'*' | b'/' => (7, 1),
                b'%' if self.nothing_after(1)? => (0, 0),
                b'%' => (7, 1),
                b'a' | b'o' if self.plain => (0, 0),
                b'a' => self.word_len("and").map_or((0, 0), |len| (3, len)),
                b'o' => self.word_len("or").map_or((0, 0), |len| (2, len)),
                b'=' if within == Within::Argument => (1, 1),
                b'=' if within != Within::Media => return self.err_at("expected \"=\".", self.at + 1, self.at + 1),
                _ => (0, 0),
            };
            if level <= min {
                // The space before `-` matters to whoever looks at it next.
                self.at = after;
                return Ok(left);
            }
            let op = self.peek();
            if self.plain && !matches!((op, level), (_, 1) | (b'+' | b'-' | b'*' | b'/', _)) {
                return self.err_at("Operators aren't allowed in plain CSS.", self.at, self.at + len);
            }
            self.at += len;
            let tight = level == 6 && self.in_calc && !(spaced && is_space(self.peek()));
            self.ws_all()?;
            let right_start = self.at;
            let right = self.binary(level, within)?;
            self.operators += 1;
            let right_slash = self.slash_operand(right);
            let slash = op == b'/' && left_slash && right_slash;
            left = if slash && !self.in_parens && !self.only_divides(left) && !self.only_divides(right) {
                self.push(Expr::Slash(left, right))
            } else {
                if op != b'/' {
                    self.no_slash(left);
                } else if self.in_parens && slash {
                    self.paren_slashes += 1;
                }
                self.no_slash(right);
                if matches!(self.s[right_start - 1], b'+' | b'-') {
                    self.strict_unary(op, left, right, left_end, start);
                }
                self.push(match (op, len) {
                    (b'a', _) => Expr::And(left, right),
                    (b'o', _) => Expr::Or(left, right),
                    (b'=', 1) => Expr::Bin(Op::Assign, left, right),
                    (b'=', _) => Expr::Bin(Op::Eq, left, right),
                    (b'!', _) => Expr::Bin(Op::Ne, left, right),
                    (b'<', 1) => Expr::Bin(Op::Lt, left, right),
                    (b'<', _) => Expr::Bin(Op::Le, left, right),
                    (b'>', 1) => Expr::Bin(Op::Gt, left, right),
                    (b'>', _) => Expr::Bin(Op::Ge, left, right),
                    (b'+', _) => Expr::Bin(Op::Add, left, right),
                    (b'-', _) => Expr::Bin(Op::Sub, left, right),
                    (b'*', _) => Expr::Bin(Op::Mul, left, right),
                    (b'%', _) => Expr::Bin(Op::Mod, left, right),
                    _ => Expr::Div(left, right),
                })
            };
            self.is_at(left, start, self.operand_end);
            left_slash = slash;
            if tight {
                self.ast.tight.push(left);
            }
            if self.plain && level > 5 && op != b'/' {
                left = self.not_css(left);
            }
        }
    }

    /// Whether no expression follows after `n` more characters.
    #[cold]
    fn nothing_after(&mut self, n: usize) -> R<bool> {
        let back = self.at;
        self.at += n;
        self.ws_all()?;
        let nothing = !self.starts_expression();
        self.at = back;
        Ok(nothing)
    }

    /// Reads something, and goes back to where it started if that fails.
    fn attempt<T>(&mut self, read: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let (at, calc, parens) = (self.at, self.in_calc, self.in_parens);
        let result = self.with_line(self.indent.line, read);
        if result.is_err() {
            (self.at, self.in_calc, self.in_parens) = (at, calc, parens);
        }
        result
    }

    /// Warns about `left -right`. The left side ends at `left_end` and all of it
    /// starts at `start`.
    #[cold]
    fn strict_unary(&mut self, op: u8, left: u32, right: u32, left_end: usize, start: usize) {
        if is_space(self.s[left_end]) {
            let (left, right) = (self.ast.outer_span(left), self.ast.outer_span(right));
            let what = What::Unary(left, if op == b'+' { "+" } else { "-" }, right);
            self.notice(Deprecation::StrictUnary, start, self.operand_end, what);
        }
    }

    /// Whether the expression that ends here may be a side of `1/2`.
    fn slash_operand(&self, e: u32) -> bool {
        let number = match self.ast.exprs[e as usize] {
            Expr::Lit(l) => matches!(self.ast.lits[l as usize].k(), K::Num(..)),
            Expr::Slash(..) | Expr::Call(_) => true,
            _ => false,
        };
        number && self.ast.in_parens.last().is_none_or(|p| p.0 != e)
    }

    /// Whether `/` next to `e` divides, though the result may still be a side
    /// of another `/`: the calls of all functions but the calculations. If the
    /// stylesheet has a function named like one, that shows when it runs.
    fn only_divides(&self, e: u32) -> bool {
        let Expr::Call(c) = self.ast.exprs[e as usize] else { return false };
        !is_calc_name(self.v.text(self.ast.calls[c as usize].sym))
    }

    /// Any other operator turns `/` next to it into plain division.
    fn no_slash(&mut self, e: u32) {
        if let Expr::Slash(l, r) = self.ast.exprs[e as usize] {
            self.ast.exprs[e as usize] = Expr::Div(l, r);
        }
    }

    /// An operand with the operators before it.
    fn unary(&mut self) -> R<u32> {
        let start = self.at;
        if self.peek() == b'(' {
            let e = self.parenthesized()?;
            let span = self.span(start, self.at);
            self.ast.in_parens.push((e, span));
            self.operand_end = self.at;
            return Ok(e);
        }
        let e = self.operand()?;
        self.is_at(e, start, self.at);
        self.operand_end = self.at;
        Ok(e)
    }

    fn operand(&mut self) -> R<u32> {
        match self.peek() {
            b'$' => {
                let sym = self.variable_name()?;
                self.variable_ref(sym)
            }
            b'"' | b'\'' => self.string(),
            b'0'..=b'9' => self.number(),
            b'.' if self.peek_at(1).is_ascii_digit() => self.number(),
            b'#' if self.peek_at(1) == b'{' => self.identifier_like(),
            b'#' => self.hash(),
            b'+' | b'-'
                if !std::mem::take(&mut self.lone_plus) && self.peek_at(1).is_ascii_digit()
                    || self.peek_at(1) == b'.' && self.peek_at(2).is_ascii_digit() =>
            {
                self.number()
            }
            b'-' if self.starts_interp_ident() => self.identifier_like(),
            c @ (b'-' | b'+' | b'/') => {
                self.at += 1;
                self.ws_all()?;
                let e = self.unary()?;
                Ok(self.push(match c {
                    b'-' => Expr::Neg(e),
                    b'+' => Expr::Pos(e),
                    _ => Expr::UnaryDiv(e),
                }))
            }
            b'&' => {
                if self.plain {
                    return self.err_at("The parent selector isn't allowed in plain CSS.", self.at, self.at + 1);
                }
                self.at += 1;
                if self.peek() == b'&' {
                    let text = "In Sass, \"&&\" means two copies of the parent selector. You probably want to use \
                                \"and\" instead.";
                    self.notice(None, self.at - 1, self.at + 1, What::Text(text));
                }
                Ok(self.push(Expr::Parent))
            }
            b'.' => self.err_at("Expected digit.", self.at + 1, self.at + 1),
            b'!' => {
                self.at += 1;
                self.ws_all()?;
                self.expect_word("important")?;
                Ok(self.word_literal("!important"))
            }
            b'[' => self.with_line(false, |p| p.bracketed()),
            b'%' => {
                self.at += 1;
                Ok(self.word_literal("%"))
            }
            b'u' | b'U' if self.peek_at(1) == b'+' => self.unicode_range(),
            _ if self.starts_ident() => self.identifier_like(),
            _ => self.err("Expected expression."),
        }
    }

    /// A list in brackets.
    fn bracketed(&mut self) -> R<u32> {
        self.at += 1;
        self.ws()?;
        if self.peek() == b']' {
            self.at += 1;
            return Ok(self.list(Vec::new(), Sep::Undecided, true));
        }
        let inner = self.expression()?;
        self.expect(b']')?;
        // A list becomes the bracketed one itself.
        match self.ast.exprs[inner as usize] {
            Expr::List(l) if std::mem::replace(&mut self.bare_list, NONE) == inner => {
                self.ast.lists[l as usize].brackets = true;
                Ok(inner)
            }
            _ => Ok(self.list(vec![inner], Sep::Undecided, true)),
        }
    }

    /// After `!global`, Dart Sass may read the global where a local is in
    /// sight, if an inner block had one of the same name.
    pub(super) fn check_hidden(&mut self, sym: u32) -> R<()> {
        if self.frame.hid.contains(&sym) && self.frame.passed.contains(&sym) && self.state(sym).is_none() {
            return self.vars.must_remember(self.module, sym);
        }
        Ok(())
    }

    /// Notes the use of a variable that a later round of a loop may find in an
    /// outer block.
    pub(super) fn note_read(&mut self, sym: u32) {
        let sure = self.local(sym).is_some_and(|l| l.global == NONE) && self.state(sym).is_none();
        if !self.frame.loops.is_empty() && !sure {
            self.frame.reads.push(sym);
        }
    }

    fn variable_ref(&mut self, sym: u32) -> R<u32> {
        let found = self.local(sym).map(|l| (l.slot, l.global));
        self.note_read(sym);
        let several = |p: &Self| {
            p.in_block || p.state(sym).is_some() || p.frame.locals.iter().filter(|l| l.sym == sym).count() > 1
        };
        let e = match found {
            Some((slot, NONE)) if self.state(sym).is_none() => Expr::Local(slot),
            Some(_) if several(self) => Expr::Sight(self.sight(sym)),
            Some((slot, global)) => Expr::Maybe(slot, global),
            None if self.state(sym).is_some() || self.in_block => Expr::Sight(self.sight(sym)),
            None => {
                let module = self.module;
                Expr::Global(self.vars.slot(module, Member::Var, sym))
            }
        };
        Ok(self.push(e))
    }

    fn number(&mut self) -> R<u32> {
        let start = self.at;
        let digits = |p: &mut Self| p.at += p.s[p.at..].iter().take_while(|c| c.is_ascii_digit()).count();
        self.at += usize::from(matches!(self.peek(), b'-' | b'+'));
        digits(self);
        if self.peek() == b'.' && self.peek_at(1).is_ascii_digit() {
            self.at += 1;
            digits(self);
        }
        if matches!(self.peek(), b'e' | b'E') {
            let sign = usize::from(matches!(self.peek_at(1), b'+' | b'-'));
            if self.peek_at(1 + sign).is_ascii_digit() {
                self.at += 1 + sign;
                digits(self);
            } else if sign == 1 {
                self.at += 2;
                return self.err("Expected digit.");
            }
        }
        let n = self.src[start..self.at].trim_start_matches('+').parse().unwrap();
        let mut unit = 0;
        if self.peek() == b'%' {
            self.at += 1;
            unit = PERCENT;
        } else if self.starts_ident() && !self.s[self.at..].starts_with(b"--") {
            // A unit stops before `-` and a digit, as in `1px-2px`.
            let mut text = String::new();
            loop {
                let start = self.at;
                while is_name(self.peek())
                    && !(self.peek() == b'-' && (self.peek_at(1).is_ascii_digit() || self.peek_at(1) == b'.'))
                {
                    self.at += 1;
                }
                let part = &self.src[start..self.at];
                if self.peek() != b'\\' && text.is_empty() {
                    unit = self.v.intern_static(part);
                    break;
                }
                text.push_str(part);
                if self.peek() != b'\\' {
                    unit = self.v.intern(&text);
                    break;
                }
                self.escape(&mut text, false)?;
            }
        }
        Ok(self.lit(V::Num(unit, n)))
    }

    pub(super) fn word_literal(&mut self, text: &'static str) -> u32 {
        let id = self.v.intern_static(text);
        self.lit(V::Str(false, id))
    }

    /// `U+0025-00FF` or `U+4??`.
    fn unicode_range(&mut self) -> R<u32> {
        let start = self.at;
        self.at += 2;
        let digits = |p: &mut Self| {
            let from = p.at;
            while p.peek().is_ascii_hexdigit() {
                p.at += 1;
            }
            p.at - from
        };
        let mut first = digits(self);
        let open = self.peek() == b'?';
        while self.peek() == b'?' {
            self.at += 1;
            first += 1;
        }
        if first == 0 {
            return self.err("Expected hex digit or \"?\".");
        }
        if first > 6 {
            return self.err_from("Expected at most 6 digits.", start);
        }
        if !open {
            if self.peek() == b'-' {
                self.at += 1;
                let from = self.at;
                match digits(self) {
                    0 => return self.err("Expected hex digit."),
                    1..=6 => {}
                    _ => return self.err_from("Expected at most 6 digits.", from),
                }
            }
            if is_name(self.peek()) {
                return self.err("Expected end of identifier.");
            }
        }
        let id = self.v.intern_static(&self.src[start..self.at]);
        Ok(self.lit(V::Str(false, id)))
    }

    /// A color, or a name after `#`.
    fn hash(&mut self) -> R<u32> {
        self.at += 1;
        let start = self.at;
        if !self.peek().is_ascii_digit() {
            let name = self.interp_ident()?;
            let parts = self.ast.parts(name);
            let color = parts.len() == 1 && parts[0] & EXPR == 0 && {
                let name = self.v.text(parts[0]);
                matches!(name.len(), 3 | 4 | 6 | 8) && name.bytes().all(|c| c.is_ascii_hexdigit())
            };
            if !color {
                let mut parts = parts.to_vec();
                parts.insert(0, self.v.intern_static("#"));
                let t = self.tpl_of(parts);
                return Ok(self.push(Expr::Text(false, t)));
            }
        }
        while self.peek().is_ascii_hexdigit() {
            self.at += 1;
        }
        let text = &self.src[start - 1..self.at];
        if !matches!(text.len(), 4 | 5 | 7 | 9) {
            return self.err("Expected hex digit.");
        }
        let n = u32::from_str_radix(&text[1..], 16).unwrap();
        let wide = |n: u32, count: u32| (0..count).fold(0, |v, i| v | ((n >> (4 * i) & 15) * 17) << (8 * i));
        let mut c = match text.len() {
            4 => Color::from_hex(wide(n, 3), 1.0),
            7 => Color::from_hex(n, 1.0),
            5 => Color::from_hex(wide(n, 4) >> 8, f64::from(wide(n, 4) & 255) / 255.0),
            _ => Color::from_hex(n >> 8, f64::from(n & 255) / 255.0),
        };
        if text.len() == 4 || text.len() == 7 {
            c.format = self.v.intern_static(text);
        }
        let v = self.v.color(c);
        Ok(self.lit(v))
    }

    pub(super) fn string(&mut self) -> R<u32> {
        let t = self.quoted_template()?;
        if t.len <= 1 {
            let id = if t.len == 0 { 0 } else { self.ast.extra[t.start as usize] };
            if id & EXPR == 0 {
                return Ok(self.lit(V::Str(true, id)));
            }
        }
        Ok(self.push(Expr::Text(true, t)))
    }

    /// The contents of a quoted string, with escapes decoded.
    fn quoted_template(&mut self) -> R<Tpl> {
        let quote = self.peek();
        self.at += 1;
        let mut parts = self.vec();
        let mut from = self.at;
        let mut decoded: Option<String> = None;
        loop {
            let c = self.peek();
            if c == quote || c == b'#' && self.peek_at(1) == b'{' {
                match decoded.take() {
                    Some(mut d) => {
                        d.push_str(&self.src[from..self.at]);
                        parts.push(self.v.intern(&d));
                    }
                    None => self.part(&mut parts, from, self.at),
                }
                if c == quote {
                    self.at += 1;
                    return Ok(self.tpl_of(parts));
                }
                let e = self.interpolation()?;
                parts.push(e);
                from = self.at;
                continue;
            }
            match c {
                0 | b'\n' | b'\r' | 0x0c => return self.unclosed(quote),
                b'\\' => {
                    let d = decoded.get_or_insert_with(String::new);
                    d.push_str(&self.src[from..self.at]);
                    self.at = unescape_in_string(self.src, self.at, d);
                    from = self.at;
                }
                _ => self.at += 1,
            }
        }
    }

    fn parenthesized(&mut self) -> R<u32> {
        let line = std::mem::replace(&mut self.indent.line, false);
        let e = self.in_parentheses();
        self.indent.line = line;
        e
    }

    fn in_parentheses(&mut self) -> R<u32> {
        if self.plain {
            return self.css_parentheses();
        }
        let slashes = self.paren_slashes;
        self.expect(b'(')?;
        let was = std::mem::replace(&mut self.in_parens, true);
        self.ws()?;
        if self.peek() == b')' {
            self.at += 1;
            self.in_parens = was;
            return Ok(self.list(Vec::new(), Sep::Undecided, false));
        }
        let first = self.space_expression()?;
        let e = if self.peek() == b':' {
            self.map(first)?
        } else if self.peek() == b',' {
            let mut items = self.vec();
            items.push(first);
            while self.peek() == b',' {
                self.at += 1;
                self.ws()?;
                if !self.starts_expression() {
                    break;
                }
                items.push(self.space_expression()?);
            }
            self.list(items, Sep::Comma, false)
        } else if self.in_calc {
            self.push(Expr::Paren(first))
        } else {
            first
        };
        self.expect(b')')?;
        // These divide wherever the parentheses are.
        self.paren_slashes = slashes;
        self.in_parens = was;
        self.bare_list = NONE;
        Ok(e)
    }

    fn map(&mut self, first: u32) -> R<u32> {
        let mut pairs = self.vec();
        let mut key = first;
        loop {
            self.expect(b':')?;
            self.ws()?;
            let value = self.space_expression()?;
            pairs.extend([key, value]);
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
            self.ws()?;
            if !self.starts_expression() {
                break;
            }
            key = self.space_expression()?;
        }
        let t = self.tpl_of(pairs);
        Ok(self.push(Expr::Map(t.start, t.len / 2)))
    }

    fn identifier_like(&mut self) -> R<u32> {
        if self.plain {
            return self.css_word();
        }
        let start = self.at;
        // The common case: a plain word.
        self.at += name_len(&self.s[start..]);
        let mut escaped = NONE;
        if self.peek() == b'\\' {
            self.at = start;
            escaped = self.escaped_name(true)?;
        }
        let c = self.peek();
        if c != b'#' || self.peek_at(1) != b'{' {
            let text = if escaped == NONE { &self.src[start..self.at] } else { self.v.text(escaped) };
            if c == b':' && unvendor(text).eq_ignore_ascii_case("progid") {
                return self.raw_function(&text.to_ascii_lowercase(), start);
            }
            if c == b'(' && text != "not" {
                return self.function(text, start);
            }
            if c == b'.' && self.peek_at(1) != b'.' {
                let id = self.v.intern(text);
                return self.namespaced(id, start);
            }
            let v = match text {
                "\u{fffd}" => return Ok(self.zero(start)),
                "not" => {
                    self.ws_all()?;
                    let e = self.unary()?;
                    return Ok(self.push(Expr::Not(e)));
                }
                "null" => V::Null,
                "true" => V::Bool(true),
                "false" => V::Bool(false),
                _ => {
                    let id = self.v.intern_static(text);
                    self.v.named_color(id).unwrap_or(V::Str(false, id))
                }
            };
            return Ok(self.lit(v));
        }
        self.at = start;
        let name = self.interp_ident()?;
        if self.peek() == b'.' && self.peek_at(1) != b'.' {
            return self.err_from("Interpolation isn't allowed in namespaces.", start);
        }
        if self.peek() == b'(' {
            let was_calc = std::mem::replace(&mut self.in_calc, false);
            let args = self.arguments(false)?;
            self.in_calc = was_calc;
            return Ok(self.css_call(name, args));
        }
        Ok(self.push(Expr::Text(false, name)))
    }

    /// The word `\0`, a hack for old browsers that stays, unlike other names
    /// with a zero.
    #[cold]
    pub(super) fn zero(&mut self, start: usize) -> u32 {
        self.word_literal(if self.src[start..].starts_with("\\0") { "\\0 " } else { "\u{fffd}" })
    }

    /// A call of a function that is certainly one of CSS.
    pub(super) fn css_call(&mut self, name: Tpl, args: Args) -> u32 {
        let call = self.push_call(Call { dynamic_name: name, ..self.call_to(0, 0, NONE, args) });
        self.push(Expr::Call(call))
    }

    /// After the name of a namespace, which is at `start`.
    pub(super) fn namespaced(&mut self, ns: u32, start: usize) -> R<u32> {
        let builtin = self.namespace(ns).flatten();
        self.at += 1;
        if self.peek() == b'$' {
            self.at += 1;
            let name = self.ident()?;
            self.public(name, start)?;
            let sym = self.v.symbol(name);
            if let Some(n) = builtin.and_then(|m| builtin_variable(m, self.v.text(sym))) {
                // `/` next to it divides, unlike with a number.
                let e = self.lit(V::Num(0, n));
                return Ok(self.push(Expr::Paren(e)));
            }
            let r = self.ns_ref(ns, sym);
            return Ok(self.push(Expr::NsVar(r)));
        }
        let start = self.at;
        let name = self.ident()?;
        self.public(name, start)?;
        let sym = self.v.symbol(name);
        let was_calc = std::mem::replace(&mut self.in_calc, false);
        let args = self.arguments(false)?;
        self.in_calc = was_calc;
        if let Some(function) = builtin.and_then(|module| builtin_function(module, self.v.text(sym))) {
            let target = behaves_as(function);
            let sym = self.v.intern_static(target);
            let slot = self.no_function();
            let call = Call { quick: quick_for(target, &args), global: false, ..self.call_to(sym, sym, slot, args) };
            let call = self.push_call(call);
            self.note_in_sight(call, target);
            return Ok(self.push(Expr::Call(call)));
        }
        let slot = self.ns_ref(ns, sym);
        let call = Call { whose: Whose::Namespace, ..self.call_to(sym, sym, slot, args) };
        let call = self.push_call(call);
        Ok(self.push(Expr::Call(call)))
    }

    /// The call may name one of the functions or mixins of the open blocks.
    pub(super) fn may_be_local(&mut self, call: u32, member: Member, sym: u32) {
        if self.in_block {
            let what = Name::Callable(member, call);
            self.waiting.push(Waiting { what, sym, slots: Vec::new(), all: Vec::new() });
        } else if !self.frame.callables.is_empty() || !self.frame.states.is_empty() {
            let slots = self.slots_of(member, sym);
            let state = self.callable_state(member, sym).unwrap_or(NONE);
            self.chain(call, &slots, state);
        }
    }

    pub(super) fn slots_of(&self, member: Member, sym: u32) -> Vec<u32> {
        let own = self.frame.callables.iter().rev().filter(|c| (c.member, c.sym) == (member, sym));
        own.map(|c| self.seen_from_here(c)).collect()
    }

    fn seen_from_here(&self, c: &LocalCallable) -> u32 {
        // A content block remembers nothing yet.
        let own = self.in_content || self.frame.callables.iter().any(|o| o.slot == c.slot && o.env == self.env);
        c.slot | if own { 0 } else { FOREIGN }
    }

    /// Lets a call look in these slots first.
    pub(super) fn chain(&mut self, call: u32, slots: &[u32], state: u32) {
        if slots.is_empty() && state == NONE {
            return;
        }
        let chain = self.push_chain(slots, self.ast.calls[call as usize].slot, state);
        let call = &mut self.ast.calls[call as usize];
        (call.whose, call.slot) = (Whose::Block, chain);
        (call.quick, call.then) = (Quick::No, Quick::No);
    }

    pub(super) fn push_chain(&mut self, slots: &[u32], global: u32, state: u32) -> u32 {
        let slots = self.tpl(slots);
        self.ast.chains.push(Chain { slots, global, state });
        self.ast.chains.len() as u32 - 1
    }

    /// Notes the local variables, functions and mixins that a call may ask for
    /// by name. They have none when the program runs.
    fn note_in_sight(&mut self, call: u32, function: &str) {
        if matches!(function, "function-exists" | "mixin-exists" | "get-function" | "get-mixin" | "call") {
            self.note_callables(call);
        }
        if self.frame.in_mixin && matches!(function, "content-exists" | "call") {
            self.ast.in_mixin.push(call);
        }
        if self.frame.locals.is_empty() && self.frame.loops.is_empty() && !self.in_block
            || !matches!(function, "variable-exists" | "call")
        {
            return;
        }
        if !self.frame.loops.is_empty() {
            self.frame.reads.push(ANY);
        }
        let mut syms: Vec<u32> = self.frame.locals.iter().map(|l| l.sym).collect();
        syms.extend(self.frame.states.iter().map(|s| s.0));
        syms.sort_unstable();
        syms.dedup();
        syms.retain(|&sym| self.in_block || self.local(sym).is_some());
        let mut found = self.vec();
        for sym in syms {
            self.note_read(sym);
            found.extend([sym, self.sight(sym)]);
        }
        let found = self.tpl_of(found);
        self.ast.in_sight.push((call, found.start, found.len));
        if self.in_block {
            let what = Name::Variables(self.ast.in_sight.len() - 1);
            self.waiting.push(Waiting { what, sym: NONE, slots: Vec::new(), all: Vec::new() });
        }
    }

    fn note_callables(&mut self, call: u32) {
        if self.frame.callables.is_empty() && self.frame.states.is_empty() && !self.in_block {
            return;
        }
        let mut all: Vec<(u32, Vec<u32>)> = Vec::new();
        for (name, _) in &self.frame.states {
            if let Some((member, name)) = remembered_callable(self.v.text(*name)) {
                let sym = self.v.intern(name);
                all.push((sym | if member == Member::Mixin { MIXIN } else { 0 }, Vec::new()));
            }
        }
        for c in self.frame.callables.iter().rev() {
            add_name(&mut all, c.name(), self.seen_from_here(c));
        }
        let found = self.chains_of(&all, true);
        self.ast.callables_in_sight.push((call, found.start, found.len));
        if self.in_block {
            let what = Name::Callables(self.ast.callables_in_sight.len() - 1);
            self.waiting.push(Waiting { what, sym: NONE, slots: Vec::new(), all });
        }
    }

    pub(super) fn chains_of(&mut self, all: &[(u32, Vec<u32>)], remember: bool) -> Tpl {
        let mut found = self.vec();
        for (name, slots) in all {
            let member = if name & MIXIN != 0 { Member::Mixin } else { Member::Function };
            let state = if remember { self.callable_state(member, name & !MIXIN) } else { None };
            let chain = self.push_chain(slots, NONE, state.unwrap_or(NONE));
            found.extend([*name, chain]);
        }
        self.tpl_of(found)
    }

    fn function(&mut self, text: &'a str, start: usize) -> R<u32> {
        let owned;
        let lower = if text.bytes().any(|b| b.is_ascii_uppercase()) {
            owned = text.to_ascii_lowercase();
            &owned
        } else {
            text
        };
        if let Some(e) = self.special_function(lower, start)? {
            return Ok(e);
        }
        if lower == "if" {
            return self.with_line(false, |p| p.if_function(start));
        }
        let calc = is_calc_name(lower) || matches!(lower, "min" | "max" | "round" | "abs");
        let was_calc = std::mem::replace(&mut self.in_calc, calc);
        let args = self.arguments(lower == "var")?;
        self.in_calc = was_calc;
        let name = self.v.intern_static(text);
        if text.starts_with("--") {
            // No stylesheet can define it.
            let name = self.tpl(&[name]);
            return Ok(self.css_call(name, args));
        }
        let sym = self.v.symbol(text);
        let module = self.module;
        let slot = self.vars.slot(module, Member::Function, sym);
        let mut call = Call { quick: quick_for(text, &args), ..self.call_to(name, sym, slot, args) };
        if self.v.tell && successor(text).is_some() {
            call.fresh = true;
            call.then = std::mem::replace(&mut call.quick, Quick::No);
        }
        let call = self.push_call(call);
        self.may_be_local(call, Member::Function, sym);
        self.note_in_sight(call, text);
        Ok(self.push(Expr::Call(call)))
    }

    /// A function of CSS with a syntax of its own.
    #[inline]
    pub(super) fn special_function(&mut self, lower: &str, start: usize) -> R<Option<u32>> {
        match unvendor(lower) {
            "url" => return self.plain_url(lower, start),
            "element" | "expression" => {}
            "calc" if lower != "calc" => {}
            _ if lower == "type" => {}
            _ => return Ok(None),
        }
        self.raw_function(lower, start).map(Some)
    }

    /// Sass's `if()`, which starts at `start`. If it doesn't parse as a call,
    /// it has the form that CSS has too.
    fn if_function(&mut self, start: usize) -> R<u32> {
        let args = match self.attempt(|p| p.arguments(false)) {
            Ok(args) => args,
            Err(error) => {
                return self.if_branches().map_err(|other| if error.unsupported { error } else { other });
            }
        };
        self.notice(Deprecation::IfFunction, start, self.at, What::If);
        if args.len != 3 || args.named_len > 0 || args.rest != NONE {
            let name = self.v.intern_static("if");
            let call = self.push_call(self.call_to(name, name, NONE, args));
            return Ok(self.push(Expr::UnevenIf(call)));
        }
        Ok(self.push(Expr::If(args.start)))
    }

    /// `(condition: value; else: value)`.
    pub(super) fn if_branches(&mut self) -> R<u32> {
        self.expect(b'(')?;
        self.ws()?;
        let was_calc = std::mem::replace(&mut self.in_calc, false);
        let mut branches = self.vec();
        while self.peek() != b')' {
            let condition = if self.scan_word("else") { NONE } else { self.if_condition()?.0 };
            self.ws()?;
            self.expect(b':')?;
            self.ws()?;
            branches.extend([condition, self.expression()?]);
            if self.peek() != b';' {
                break;
            }
            self.at += 1;
            self.ws()?;
        }
        self.expect(b')')?;
        self.in_calc = was_calc;
        let t = self.tpl_of(branches);
        Ok(self.push(Expr::Branches(t)))
    }

    fn condition(&mut self, kind: Condition, parts: Vec<u32>, start: usize) -> u32 {
        let t = self.tpl_of(parts);
        let e = self.push(Expr::Condition(kind, t));
        self.is_at(e, start, self.at);
        e
    }

    /// Returns the condition, and whether it is one that a browser may replace
    /// with any text, so that whatever is next to it has to stay as it is.
    fn if_condition(&mut self) -> R<(u32, bool)> {
        let start = self.at;
        if self.scan_word("not") {
            self.space_after("not")?;
            let of = self.if_group()?.0;
            return Ok((self.condition(Condition::Not, vec![of], start), false));
        }
        let first = self.if_group()?;
        let (mut all, mut last) = (vec![first.0], first.1);
        let mut joined = None;
        let mut text: Option<Vec<u32>> = None;
        // The first condition that a browser may replace.
        let mut replaced = NONE;
        self.ws()?;
        loop {
            let word = [("and", Condition::And), ("or", Condition::Or)]
                .into_iter()
                .find(|(word, kind)| joined.is_none_or(|j| j == *kind) && self.scan_word(word));
            let next = if let Some((word, kind)) = word {
                self.space_after(if text.is_some() { word } else { "and" })?;
                joined = Some(kind);
                self.if_group()?
            } else if last && !matches!(self.peek(), b')' | b':') {
                self.if_group()?
            } else if let Some(found) = self.substitution()? {
                (found, true)
            } else {
                break;
            };
            if word.is_none() && text.is_none() {
                replaced = if last { all[all.len() - 1] } else { next.0 };
                let mut parts = self.vec();
                for (i, &e) in all.iter().enumerate() {
                    if i > 0 {
                        self.word(&mut parts, if joined == Some(Condition::And) { " and " } else { " or " });
                    }
                    self.condition_text(e, replaced, &mut parts)?;
                }
                text = Some(parts);
            }
            match &mut text {
                Some(parts) => {
                    self.word(parts, word.map_or(" ", |w| if w.0 == "and" { " and " } else { " or " }));
                    self.condition_text(next.0, replaced, parts)?;
                }
                None => all.push(next.0),
            }
            last = next.1;
            self.ws()?;
        }
        Ok(match (text, joined) {
            (Some(parts), _) => (self.condition(Condition::Text, parts, start), true),
            (None, Some(kind)) => (self.condition(kind, all, start), false),
            (None, None) => first,
        })
    }

    /// White space after a word that messages call `word`.
    fn space_after(&mut self, word: &str) -> R<()> {
        if self.peek() == b'(' {
            return self.err(&no_space_after(word));
        }
        self.ws()
    }

    /// One condition without `not`, `and` or `or`.
    fn if_group(&mut self) -> R<(u32, bool)> {
        let start = self.at;
        if self.peek() == b'(' {
            self.at += 1;
            self.ws()?;
            let of = self.if_condition()?.0;
            self.expect(b')')?;
            return Ok((self.condition(Condition::Parens, vec![of], start), false));
        }
        if self.scan_exact("sass") {
            self.expect(b'(')?;
            self.ws()?;
            let of = self.expression()?;
            self.expect(b')')?;
            if self.plain {
                return self.err_from("sass() conditions aren't allowed in plain CSS", start);
            }
            return Ok((self.condition(Condition::Sass, vec![of], start), false));
        }
        let name = self.interp_ident()?;
        let mut parts = self.vec();
        parts.extend_from_slice(self.ast.parts(name));
        let plain = (parts[0] & EXPR == 0).then(|| self.v.text(parts[0]));
        let lower = plain.map(str::to_ascii_lowercase);
        let mut replaced = lower.as_deref().is_some_and(|n| matches!(n, "if" | "var" | "attr"));
        if plain.is_none() && self.peek() != b'(' {
            replaced = true;
        } else {
            if lower.as_deref().is_some_and(|n| matches!(n, "and" | "or" | "not")) && self.peek() == b'(' {
                return self.err(&no_space_after(plain.unwrap()));
            }
            self.condition_arguments(&mut parts)?;
        }
        Ok((self.condition(Condition::Text, parts, start), replaced))
    }

    fn condition_arguments(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.expect(b'(')?;
        self.word(parts, "(");
        self.ws()?;
        parts.append(&mut self.raw_value(Raw::Condition)?);
        self.expect(b')')?;
        self.word(parts, ")");
        Ok(())
    }

    /// A condition that a browser may replace with any text, if one is here.
    fn substitution(&mut self) -> R<Option<u32>> {
        let start = self.at;
        let mut parts = self.vec();
        if self.peek() == b'#' {
            let e = self.interpolation()?;
            parts.push(e);
        } else if let Some(name) = ["if", "var", "attr"].into_iter().find(|name| self.scan_word(name)) {
            self.word(&mut parts, name);
        } else {
            return Ok(None);
        }
        if parts[0] & EXPR == 0 {
            self.condition_arguments(&mut parts)?;
        }
        Ok(Some(self.condition(Condition::Text, parts, start)))
    }

    /// Adds a condition to the text around `replaced`.
    fn condition_text(&mut self, e: u32, replaced: u32, parts: &mut Vec<u32>) -> R<()> {
        let Expr::Condition(kind, of) = self.ast.exprs[e as usize] else { unreachable!() };
        let (open, between, close) = match kind {
            Condition::Sass => {
                let sass = self.ast.expr_spans[e as usize];
                return error_at(
                    "if() conditions with arbitrary substitutions may not contain sass() expressions.",
                    Marks::with(
                        self.ast.expr_spans[replaced as usize],
                        "arbitrary substitution",
                        vec![(Place::Source(sass), "sass() expression".to_owned())],
                    ),
                );
            }
            Condition::Text => {
                parts.extend_from_slice(self.ast.parts(of));
                return Ok(());
            }
            Condition::Not => ("not ", "", ""),
            Condition::Parens => ("(", "", ")"),
            Condition::And => ("", " and ", ""),
            Condition::Or => ("", " or ", ""),
        };
        self.word(parts, open);
        for i in 0..of.len {
            if i > 0 {
                self.word(parts, between);
            }
            self.condition_text(self.ast.extra[(of.start + i) as usize], replaced, parts)?;
        }
        self.word(parts, close);
        Ok(())
    }

    /// `url(...)` with an unquoted address, also with a vendor prefix, which
    /// Dart Sass leaves out.
    fn plain_url(&mut self, name: &str, start: usize) -> R<Option<u32>> {
        let mut parts = self.vec();
        let back = self.at;
        let invalid = name != "url" && {
            self.at += 1;
            let result = self.attempt(|p| p.expression());
            self.at = back;
            result.is_err()
        };
        if !self.url_contents("url", &mut parts)? {
            return Ok(None);
        }
        let t = self.tpl_of(parts);
        if invalid {
            self.notice(
                Deprecation::FunctionName,
                start,
                self.at,
                What::Prefixed("url()", "be parsed as SassScript", t),
            );
        }
        Ok(Some(self.push(Expr::Text(false, t))))
    }

    /// A function whose argument is not an expression: `expression(...)`,
    /// `progid:A.B(...)` and others.
    pub(super) fn raw_function(&mut self, name: &str, start: usize) -> R<u32> {
        let mut head = name.to_owned();
        while matches!(self.peek(), b':' | b'.' | b'a'..=b'z' | b'A'..=b'Z') {
            head.push(self.peek() as char);
            self.at += 1;
        }
        self.expect(b'(')?;
        head.push('(');
        let prefixed = unvendor(name) != name;
        let mut then = "";
        if prefixed && name.ends_with("expression") {
            let back = self.at;
            let read = self.attempt(|p| {
                p.ws()?;
                if p.peek() == b')' {
                    return Ok(true);
                }
                let argument = p.expression()?;
                p.expect(b')')?;
                Ok(p.is_plain_css(argument))
            });
            self.at = back;
            then = match read {
                Ok(true) => "",
                Ok(false) => "be parsed as SassScript",
                Err(_) => "no longer be valid syntax",
            };
        }
        let mut parts = self.vec();
        parts.push(self.v.intern(&head));
        parts.append(&mut self.raw_value(Raw::Filter)?);
        let inside = self.tpl(&parts[1..]);
        self.expect(b')')?;
        self.word(&mut parts, ")");
        let t = self.tpl_of(parts);
        if !then.is_empty() {
            self.notice(Deprecation::FunctionName, start, self.at, What::Prefixed("expression()", then, inside));
        } else if prefixed && name.ends_with("progid") {
            self.notice(Deprecation::FunctionName, start, self.at, What::Prefixed("progid:...()", then, t));
        }
        Ok(self.push(Expr::Text(false, t)))
    }

    /// Whether an expression certainly has the same value as plain CSS.
    fn is_plain_css(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => matches!(self.ast.lits[l as usize].k(), K::Num(..) | K::Str(..) | K::Color(_)),
            Expr::Text(..) => true,
            _ => false,
        }
    }

    /// Adds `name(...)` if this is a URL without quotes. Otherwise it reads
    /// nothing.
    pub(super) fn url_contents(&mut self, name: &str, parts: &mut Vec<u32>) -> R<bool> {
        if self.peek() != b'(' {
            return Ok(false);
        }
        let (back, before) = (self.at, parts.len());
        self.at += 1;
        while is_space(self.peek()) {
            self.at += 1;
        }
        parts.push(self.v.intern(&format!("{name}(")));
        let mut from = self.at;
        loop {
            match self.peek() {
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                b'\\' => {
                    self.part(parts, from, self.at);
                    let mut text = String::new();
                    self.escape(&mut text, false)?;
                    parts.push(self.v.intern(&text));
                    from = self.at;
                }
                b'!' | b'%' | b'&' | b'#' | b'*'..=b'~' | 0x80.. => self.at += 1,
                b')' => {
                    self.at += 1;
                    self.part(parts, from, self.at);
                    return Ok(true);
                }
                _ => {
                    self.part(parts, from, self.at);
                    while is_space(self.peek()) {
                        self.at += 1;
                    }
                    from = self.at;
                    if self.peek() != b')' {
                        break;
                    }
                }
            }
        }
        self.at = back;
        parts.truncate(before);
        Ok(false)
    }

    /// `url(...)` of an `@import`, as a part of a template.
    pub(super) fn url(&mut self) -> R<u32> {
        self.expect_word("url")?;
        Ok(self.function("url", self.at - 3)? | EXPR)
    }

    /// The second argument of `var()` may be empty.
    pub(super) fn arguments(&mut self, var: bool) -> R<Args> {
        self.with_line(false, |p| p.arguments_in_parens(var))
    }

    fn arguments_in_parens(&mut self, var: bool) -> R<Args> {
        self.expect(b'(')?;
        let (mut positional, mut named) = (self.vec(), self.vec());
        let (mut rest, mut keyword_rest) = (NONE, NONE);
        loop {
            self.ws()?;
            if !self.starts_expression() {
                break;
            }
            if self.peek() == b'$' {
                // `$name: value`, unless it is just a variable.
                let back = self.at;
                self.at += 1;
                let name = self.ident()?;
                let end = self.at;
                self.ws()?;
                if self.peek() == b':' {
                    self.at += 1;
                    self.ws()?;
                    let sym = self.v.symbol(name);
                    if named.chunks(2).any(|p: &[u32]| p[0] == sym) {
                        return self.err_at("Duplicate argument.", back, end);
                    }
                    let e = self.space_list(Within::Argument)?;
                    if rest != NONE {
                        let text = "Named arguments must come before rest arguments.\nThis will be an error in Dart \
                                    Sass 2.0.0.";
                        self.after_rest(text, "named argument", self.span(back, self.at), rest);
                    }
                    named.extend([sym, e]);
                    if self.peek() != b',' {
                        break;
                    }
                    self.at += 1;
                    continue;
                }
                self.at = back;
            }
            let e = self.space_list(Within::Argument)?;
            if self.s[self.at..].starts_with(b"...") {
                self.at += 3;
                self.ws()?;
                if rest == NONE {
                    rest = e;
                } else {
                    keyword_rest = e;
                    if self.peek() == b',' {
                        self.at += 1;
                        self.ws()?;
                    }
                    break;
                }
            } else if !named.is_empty() {
                let message = "Positional arguments must come before keyword arguments.";
                return error_at(message, Marks::at(self.ast.outer_span(e)));
            } else {
                positional.push(e);
                if rest != NONE {
                    let text = "Positional arguments must come before rest arguments.\nThis will be an error in Dart \
                                Sass 2.0.0.";
                    self.after_rest(text, "positional argument", self.ast.outer_span(e), rest);
                }
            }
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
            if var && positional.len() == 1 && rest == NONE {
                self.ws()?;
                if self.peek() == b')' {
                    positional.push(self.word_literal(""));
                    break;
                }
            }
        }
        self.expect(b')')?;
        let p = self.tpl_of(positional);
        let n = self.tpl_of(named);
        Ok(Args { start: p.start, len: p.len, named: n.start, named_len: n.len / 2, rest, keyword_rest })
    }

    /// Warns about an argument after `$rest...`.
    #[cold]
    fn after_rest(&mut self, text: &'static str, label: &str, span: Span, rest: u32) {
        let rest = Place::Source(self.ast.outer_span(rest));
        let marks = Marks::with(span, label, vec![(rest, "rest argument".to_owned())]);
        self.notices.push(Notice { kind: Some(Deprecation::MisplacedRest), marks, what: What::Text(text) });
    }

    // ---- names and calls ------------------------------------------------

    pub(super) fn local(&self, sym: u32) -> Option<&Local> {
        self.frame.locals.iter().rev().find(|l| l.sym == sym)
    }

    pub(super) fn namespace(&self, ns: u32) -> Option<Option<&'static str>> {
        self.namespaces.iter().find(|n| n.0 == ns).map(|n| n.1)
    }

    /// Checks the name of a member that belongs to another module. The message
    /// is about everything from `start`.
    pub(super) fn public(&self, name: &str, start: usize) -> R<()> {
        if name.starts_with(['-', '_']) {
            return self.err_from("Private members can't be accessed from outside their modules.", start);
        }
        Ok(())
    }

    pub(super) fn ns_ref(&mut self, ns: u32, sym: u32) -> u32 {
        self.ast.ns_refs.push(NsRef { env: self.env, ns, sym });
        self.ast.ns_refs.len() as u32 - 1
    }

    pub(super) fn call_to(&self, name: u32, sym: u32, slot: u32, args: Args) -> Call {
        Call {
            name,
            sym,
            env: self.env,
            slot,
            whose: Whose::Global,
            args,
            span: Span(0, 0),
            content: NONE,
            dynamic_name: NO_TPL,
            quick: Quick::No,
            global: true,
            fresh: false,
            then: Quick::No,
        }
    }

    pub(super) fn push_call(&mut self, call: Call) -> u32 {
        self.ast.calls.push(call);
        self.ast.calls.len() as u32 - 1
    }
}

fn no_space_after(word: &str) -> String {
    format!("Whitespace is required between \"{word}\" and \"(\"")
}

/// Adds a slot to those of a name.
pub fn add_name(all: &mut Vec<(u32, Vec<u32>)>, name: u32, slot: u32) {
    match all.iter_mut().find(|a| a.0 == name) {
        Some(known) => known.1.push(slot),
        None => all.push((name, vec![slot])),
    }
}

/// The shortcut for a call to a built-in function, if it has one.
fn quick_for(name: &str, args: &Args) -> Quick {
    if args.rest != NONE {
        return Quick::No;
    }
    match (name, args.len) {
        ("map-get", 2) => Quick::MapGet,
        ("type-of", 1) => Quick::TypeOf,
        _ => Quick::No,
    }
}

/// Functions that are always calculations unless a stylesheet defines them.
pub fn is_calc_name(name: &str) -> bool {
    matches!(
        name,
        "calc"
            | "clamp"
            | "hypot"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "sqrt"
            | "exp"
            | "sign"
            | "mod"
            | "rem"
            | "pow"
            | "log"
    )
}

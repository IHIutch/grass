//! What is different in the indented syntax (`.sass`): a newline ends a
//! statement, and a block is what is indented deeper than the line before it.
//!
//! The parser stands at the newline after a statement, not after it, and looks
//! ahead for how deep the next line is.

use super::Parser;
use crate::program::ast::*;
use crate::values::*;

/// Where the parser is in the indented syntax.
#[derive(Clone, Copy, Default)]
pub(super) struct Indent {
    /// Whether the file is written in it. If not, nothing else here is used.
    pub on: bool,
    /// Whether a newline ends what is being read. Not so within brackets.
    pub line: bool,
    /// How deep the current line is.
    current: usize,
    /// How deep the next one is and where its text starts, once known.
    next: Option<(usize, usize)>,
    /// Whether the file is indented with spaces, once known.
    pub spaces: Option<bool>,
    /// Whether the last block that ended had nothing in it.
    pub empty: bool,
}

impl Indent {
    pub fn new(on: bool) -> Self {
        Indent { on, line: on, ..Indent::default() }
    }
}

impl<'a> Parser<'_, 'a> {
    /// Runs `f` where newlines are only white space, or where they are not.
    pub(super) fn with_line<T>(&mut self, line: bool, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let was = std::mem::replace(&mut self.indent.line, line && self.indent.on);
        let done = f(self);
        self.indent.line = was;
        done
    }

    /// Skips white space and comments, and newlines in any case.
    pub(super) fn ws_all(&mut self) -> R<()> {
        self.with_line(false, |p| p.ws())
    }

    /// At the end of a line of the indented syntax.
    pub(super) fn at_line_end(&self) -> bool {
        self.at >= self.s.len() || is_newline(self.s[self.at])
    }

    /// Whether a block starts here.
    pub(super) fn at_block(&mut self) -> R<bool> {
        if self.indent.on {
            return Ok(self.at_line_end() && self.peek_indentation()? > self.indent.current);
        }
        Ok(self.peek() == b'{')
    }

    /// Fails if the statement does not end here. `what` it is.
    pub(super) fn end_of_line(&mut self, what: &str) -> R<()> {
        let semicolon = self.peek() == b';';
        if semicolon {
            self.at += 1;
            self.ws()?;
        }
        if !self.at_line_end() {
            return self.err(if semicolon {
                "multiple statements on one line are not supported in the indented syntax."
            } else {
                "expected newline."
            });
        }
        if self.peek_indentation()? <= self.indent.current {
            return Ok(());
        }
        let at = self.indent.next.unwrap().1;
        self.err_at(&format!("Nothing may be indented beneath a {what}."), at, at)
    }

    // ---- how deep lines are ----------------------------------------------

    fn read_indentation(&mut self) -> R<usize> {
        self.peek_indentation()?;
        let (depth, end) = self.indent.next.take().unwrap();
        self.indent.current = depth;
        self.at = end;
        Ok(depth)
    }

    fn peek_indentation(&mut self) -> R<usize> {
        if let Some((depth, _)) = self.indent.next {
            return Ok(depth);
        }
        let mut at = self.at;
        if at < self.s.len() && !is_newline(self.s[at]) {
            return self.err("Expected newline.");
        }
        let mut start = at;
        while at < self.s.len() && is_newline(self.s[at]) {
            start = at + 1;
            at = start + self.s[start..].iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
        }
        if at >= self.s.len() {
            self.indent.next = Some((0, at));
            return Ok(0);
        }
        let space = &self.s[start..at];
        let (tab, blank) = (space.contains(&b'\t'), space.contains(&b' '));
        let wrong = match self.indent.spaces {
            _ if tab && blank => Some("Tabs and spaces may not be mixed."),
            Some(true) if tab => Some("Expected spaces, was tabs."),
            Some(false) if blank => Some("Expected tabs, was spaces."),
            _ => None,
        };
        if let Some(wrong) = wrong {
            return self.err_at(wrong, start, at);
        }
        if !space.is_empty() {
            self.indent.spaces.get_or_insert(blank);
        }
        self.indent.next = Some((at - start, at));
        Ok(at - start)
    }

    // ---- statements -------------------------------------------------------

    /// All statements of a file.
    pub(super) fn lines(&mut self) -> R<()> {
        let blank = |c: &&u8| matches!(c, b' ' | b'\t') || is_newline(**c);
        let first = self.at + self.s[self.at..].iter().take_while(blank).count();
        let line = self.s[..first].iter().rposition(|&c| is_newline(c)).map_or(self.at, |i| i + 1);
        if first > line {
            return self.err_at("Indenting at the beginning of the document is illegal.", line, first);
        }
        self.at = first;
        let mark = self.tmp.len();
        while self.at < self.s.len().min(self.stop) {
            let start = self.at;
            self.line_statement()?;
            if self.ends.is_some() {
                self.ends_here(start, mark);
            }
            self.read_indentation()?;
        }
        Ok(())
    }

    /// The statements that are indented deeper than the line before them.
    pub(super) fn deeper_lines(&mut self) -> R<()> {
        let parent = self.indent.current;
        let mut own = None;
        while self.peek_indentation()? > parent {
            let depth = self.read_indentation()?;
            let expected = *own.get_or_insert(depth);
            if depth != expected {
                let message = format!("Inconsistent indentation, expected {expected} spaces.");
                return self.err_at(&message, self.at - depth, self.at);
            }
            self.line_statement()?;
        }
        self.indent.empty = own.is_none();
        Ok(())
    }

    fn line_statement(&mut self) -> R<()> {
        let start = self.at;
        match self.peek() {
            b'/' if self.peek_at(1) == b'/' => self.silent_lines()?,
            b'/' if self.peek_at(1) == b'*' => {
                let s = self.loud_lines()?;
                self.add(s, start);
            }
            b'+' if self.starts_ident_at(1) => {
                self.seen_non_use = true;
                self.at += 1;
                let s = self.include(start)?;
                self.add(s, start);
            }
            b'=' => {
                self.seen_non_use = true;
                self.at += 1;
                self.ws_all()?;
                let s = self.define(true, start)?;
                self.add(s, start);
            }
            // This tells a rule from an old way to write declarations.
            b'\\' => {
                self.at += 1;
                let s = self.style_rule()?;
                self.add(s, start + 1);
            }
            _ => self.statement(start)?,
        }
        Ok(())
    }

    /// Goes to an `@else` that belongs to the `@if` at this depth.
    pub(super) fn else_at(&mut self, depth: usize) -> R<bool> {
        if self.peek_indentation()? != depth {
            return Ok(false);
        }
        let back = (self.at, self.indent);
        self.read_indentation()?;
        if self.expect(b'@').is_ok() && self.scan_word("else") {
            return Ok(true);
        }
        (self.at, self.indent) = back;
        Ok(false)
    }

    pub(super) fn depth_of_line(&self) -> usize {
        self.indent.current
    }

    // ---- comments ---------------------------------------------------------

    fn skip_line(&mut self) {
        while !self.at_line_end() {
            self.at += 1;
        }
    }

    /// A silent comment goes on in the lines that are deeper than it.
    fn silent_lines(&mut self) -> R<()> {
        let parent = self.indent.current;
        loop {
            self.skip_line();
            if self.peek_indentation()? <= parent {
                return Ok(());
            }
            self.read_indentation()?;
        }
    }

    /// So does a loud one, whether or not `*/` ends it.
    fn loud_lines(&mut self) -> R<Stmt> {
        let start = self.at;
        let parent = self.indent.current;
        let mut parts = self.vec();
        self.at += 2;
        self.word(&mut parts, "/*");
        let mut first = true;
        let end = loop {
            if !first {
                self.word(&mut parts, "\n * ");
            } else {
                let from = self.at;
                while matches!(self.peek(), b' ' | b'\t') {
                    self.at += 1;
                }
                if is_newline(self.peek()) {
                    self.read_indentation()?;
                    self.word(&mut parts, " ");
                } else {
                    self.part(&mut parts, from, self.at);
                }
            }
            first = false;
            for _ in 3..self.indent.current.saturating_sub(parent) {
                self.word(&mut parts, " ");
            }
            if self.comment_line(&mut parts)? {
                let end = self.at;
                self.after_comment(start, parent)?;
                break end;
            }
            if self.peek_indentation()? <= parent {
                self.word(&mut parts, " */");
                break self.at;
            }
            while is_newline(self.peek_at(self.newline_len())) {
                self.at += self.newline_len();
                self.word(&mut parts, "\n *");
            }
            self.read_indentation()?;
        };
        let line = self.s[..start].iter().rposition(|&b| is_newline(b)).map_or(0, |i| i + 1);
        let text = self.tpl_of(parts);
        let c = Comment { text, column: (start - line) as u32, span: self.span(start, end) };
        Ok(Stmt::Comment(store(&mut self.ast.comments, c)))
    }

    /// The rest of a line of a comment. Returns whether the comment ends there.
    fn comment_line(&mut self, parts: &mut Vec<u32>) -> R<bool> {
        let mut from = self.at;
        let mut closed = false;
        while !closed && !self.at_line_end() {
            if self.peek() == b'#' && self.peek_at(1) == b'{' {
                self.part(parts, from, self.at);
                let e = self.interpolation()?;
                parts.push(e);
                from = self.at;
                continue;
            }
            closed = self.peek() == b'*' && self.peek_at(1) == b'/';
            self.at += 1 + usize::from(closed);
        }
        self.part(parts, from, self.at);
        Ok(closed)
    }

    /// Only more comments may stand between the end of the comment at `start`
    /// and the next statement.
    fn after_comment(&mut self, start: usize, parent: usize) -> R<()> {
        let end = self.at;
        self.ws()?;
        while is_newline(self.peek()) && self.peek_indentation()? > parent {
            self.read_indentation()?;
        }
        if self.at_line_end() {
            return Ok(());
        }
        let extra = self.at;
        let comment = (Place::Source(self.span(start, end)), "comment".to_owned());
        error_at(
            "Unexpected text after end of comment",
            Marks::with(self.span(extra, self.at), "extra text", vec![comment]),
        )
    }

    fn newline_len(&self) -> usize {
        1 + usize::from(self.s[self.at..].starts_with(b"\r\n"))
    }

    // ---- selectors and URLs -----------------------------------------------

    /// At a newline in a selector: whether it goes on in the next line, as it
    /// does after a comma that is not escaped. The text since `from` is not in `parts` yet.
    pub(super) fn selector_goes_on(&self, parts: &[u32], from: usize) -> bool {
        let mut last = self.src[from..self.at].trim_end();
        for &p in parts.iter().rev() {
            if !last.is_empty() || p & EXPR != 0 {
                break;
            }
            last = self.v.text(p).trim_end();
        }
        last.ends_with(',')
    }

    /// The URL of an `@import` without quotes. None if it has quotes or is
    /// written `url(...)`.
    pub(super) fn bare_url(&mut self) -> Option<&'a str> {
        let function = self.s[self.at..].get(..4).is_some_and(|s| s.eq_ignore_ascii_case(b"url("));
        if !self.indent.on || function || matches!(self.peek(), b'"' | b'\'') {
            return None;
        }
        let start = self.at;
        while !self.at_line_end() && !matches!(self.peek(), b',' | b';') {
            self.at += 1;
        }
        Some(&self.src[start..self.at])
    }
}

//! Characters, words, white space and comments.

use super::Parser;
use crate::values::*;

impl<'a> Parser<'_, 'a> {
    pub(super) fn peek(&self) -> u8 {
        if self.at < self.s.len() { self.s[self.at] } else { 0 }
    }
    pub(super) fn peek_at(&self, n: usize) -> u8 {
        self.s.get(self.at + n).copied().unwrap_or(0)
    }
    /// Fails at the next character.
    #[cold]
    pub(super) fn err<T>(&self, message: &str) -> R<T> {
        let at = self.at.min(self.s.len());
        if self.matched.1 == at {
            // Dart Sass points at the last token of some kinds, if there was
            // nothing after it.
            return self.err_at(message, self.matched.0, at);
        }
        let at = before_newlines(self.s, at);
        self.err_at(message, at, at)
    }
    /// Fails on a piece of source.
    #[cold]
    pub(super) fn err_at<T>(&self, message: &str, start: usize, end: usize) -> R<T> {
        error_at(message, Marks::at(self.span(start, end)))
    }
    /// Fails on what was read since `start`.
    pub(super) fn err_from<T>(&self, message: &str, start: usize) -> R<T> {
        self.err_at(message, start, self.at)
    }
    pub(super) fn span(&self, start: usize, end: usize) -> Span {
        Span(self.base + start as u32, self.base + end as u32)
    }
    pub(super) fn todo<T>(&self, message: &str) -> R<T> {
        let line = 1 + self.s[..self.at.min(self.s.len())].iter().filter(|&&b| b == b'\n').count();
        unsupported(format!("{message} (line {line})"))
    }
    /// Scans a character.
    pub(super) fn take(&mut self, c: u8) -> bool {
        let found = self.peek() == c;
        self.at += usize::from(found);
        found
    }
    pub(super) fn expect(&mut self, c: u8) -> R<()> {
        if self.take(c) { Ok(()) } else { self.err(&format!("expected \"{}\".", c as char)) }
    }

    /// Skips whitespace and comments.
    pub(super) fn ws(&mut self) -> R<()> {
        loop {
            let c = self.peek();
            if is_space(c) {
                if self.indent.line && is_newline(c) {
                    return Ok(());
                }
                self.at += 1 + spaces(&self.s[self.at + 1..]);
            } else if c == b'/' && matches!(self.peek_at(1), b'/' | b'*') {
                if self.plain && self.peek_at(1) == b'/' {
                    return Ok(());
                }
                self.comment()?;
            } else {
                return Ok(());
            }
        }
    }

    /// `ws` where there must be some.
    pub(super) fn some_ws(&mut self) -> R<()> {
        let from = self.at;
        self.ws()?;
        if self.at == from && !is_space(self.peek()) { self.err("Expected whitespace.") } else { Ok(()) }
    }

    pub(super) fn comment(&mut self) -> R<()> {
        if self.peek_at(1) == b'/' {
            self.matched = (self.at, self.at + 2);
            self.at += find_byte(b'\n', &self.s[self.at..]);
            if self.plain {
                self.at -= usize::from(self.s[self.at - 1] == b'\r');
                return self.err_from("Silent comments aren't allowed in plain CSS.", self.matched.0);
            }
            return Ok(());
        }
        self.at += 2;
        loop {
            self.at = self.s.len().min(self.at + find_byte(b'*', &self.s[self.at..]) + 1);
            match self.peek() {
                b'/' => break self.at += 1,
                _ if self.at == self.s.len() => return self.err("expected more input."),
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn starts_ident(&self) -> bool {
        self.starts_ident_at(0)
    }
    pub(super) fn starts_ident_at(&self, n: usize) -> bool {
        let c = self.peek_at(n);
        is_name_start(c)
            || c == b'\\'
            || c == b'-' && (is_name_start(self.peek_at(n + 1)) || matches!(self.peek_at(n + 1), b'-' | b'\\'))
    }
    /// Whether an identifier starts here, counting `#{`.
    pub(super) fn starts_interp_ident(&self) -> bool {
        self.interp_ident_at(0)
    }
    pub(super) fn interp_ident_at(&self, at: usize) -> bool {
        let n = at + usize::from(self.peek_at(at) == b'-');
        self.starts_ident_at(at) || self.peek_at(n) == b'#' && self.peek_at(n + 1) == b'{'
    }

    /// Fails because there is no identifier here. A dash could start one.
    pub(super) fn no_ident<T>(&mut self) -> R<T> {
        self.err("Expected identifier.")
    }

    /// The name of a variable from its `$` on.
    pub(super) fn variable_name(&mut self) -> R<u32> {
        let start = self.at;
        self.at += 1;
        let name = self.ident()?;
        if self.plain {
            return self.err_from("Sass variables aren't allowed in plain CSS.", start);
        }
        Ok(self.v.symbol(name))
    }

    pub(super) fn ident(&mut self) -> R<&'a str> {
        if !is_name_start(self.peek()) && !self.starts_ident() {
            return self.no_ident();
        }
        let start = self.at;
        self.at += name_len(&self.s[start..]);
        if self.peek() != b'\\' {
            return Ok(&self.src[start..self.at]);
        }
        self.at = start;
        let id = self.escaped_name(true)?;
        Ok(self.v.text(id))
    }

    /// The rest of a name that has escapes. `starts` if none of it came before.
    pub(super) fn escaped_name(&mut self, starts: bool) -> R<u32> {
        let mut text = std::mem::take(&mut self.name);
        text.clear();
        loop {
            let n = name_len(&self.s[self.at..]);
            text.push_str(&self.src[self.at..self.at + n]);
            self.at += n;
            if self.peek() != b'\\' {
                let id = self.v.intern(&text);
                self.name = text;
                return Ok(id);
            }
            let first = starts && text.len() == n && (n == 0 || text == "-");
            self.escape(&mut text, first)?;
        }
    }

    /// Adds the escape that comes next. See `unescape`.
    pub(super) fn escape(&mut self, text: &mut String, starts: bool) -> R<()> {
        match unescape(self.src, self.at, starts, text) {
            Some(end) => self.at = end,
            None => {
                self.at += 1;
                return self.err("Expected escape sequence.");
            }
        }
        Ok(())
    }

    /// Where `word` in any case ends that starts at `at`, if it is there.
    fn word_end(&self, mut at: usize, word: &str) -> Option<usize> {
        for wanted in word.bytes() {
            let c = *self.s.get(at)?;
            let (c, end) = if c == b'\\' { escaped(self.src, at)? } else { (c as char, at + 1) };
            if !c.eq_ignore_ascii_case(&(wanted as char)) {
                return None;
            }
            at = end;
        }
        Some(at)
    }

    /// Whether the character after the next `n` is that letter.
    pub(super) fn letter_at(&self, n: usize, letter: &str) -> bool {
        self.word_end(self.at + n, letter).is_some()
    }

    /// Takes a word in any case, or fails where it should start.
    pub(super) fn expect_word(&mut self, word: &str) -> R<()> {
        let Some(end) = self.word_end(self.at, word) else {
            return self.err(&format!("Expected \"{word}\"."));
        };
        self.at = end;
        Ok(())
    }

    /// Whether an expression may start here.
    pub(super) fn starts_expression(&self) -> bool {
        match self.peek() {
            b'.' => self.peek_at(1) != b'.',
            b'!' => self.letter_at(1, "i") || is_space(self.peek_at(1)),
            b'(' | b'/' | b'[' | b'\'' | b'"' | b'#' | b'+' | b'-' | b'\\' | b'$' | b'&' | b'%' => true,
            c => is_name_start(c) || c.is_ascii_digit(),
        }
    }

    /// Scans a word as it is.
    pub(super) fn scan_exact(&mut self, word: &str) -> bool {
        let exact = |&len: &usize| resolved(&self.src[self.at..self.at + len]).as_deref() == Some(word);
        let len = self.word_len(word).filter(exact);
        self.at += len.unwrap_or(0);
        len.is_some()
    }

    /// Scans a word in any case.
    pub(super) fn scan_word(&mut self, word: &str) -> bool {
        let len = self.word_len(word);
        self.at += len.unwrap_or(0);
        len.is_some()
    }

    /// How long that word in any case is here, if it is here.
    pub(super) fn word_len(&self, word: &str) -> Option<usize> {
        let end = self.word_end(self.at, word)?;
        let next = self.s.get(end).copied().unwrap_or(0);
        (!is_name(next)).then_some(end - self.at)
    }
}

/// How many bytes of a name `s` starts with.
#[inline(always)]
pub fn name_len(s: &[u8]) -> usize {
    match s.get(..8).map(|word| others(u64::from_le_bytes(word.try_into().unwrap()))) {
        Some(others) if others != 0 => others.trailing_zeros() as usize / 8,
        Some(_) => 8 + long_name_len(&s[8..]),
        None => s.iter().take_while(|&&b| is_name(b)).count(),
    }
}

#[inline(never)]
fn long_name_len(s: &[u8]) -> usize {
    let mut at = 0;
    while let Some(word) = s.get(at..at + 8) {
        let others = others(u64::from_le_bytes(word.try_into().unwrap()));
        if others != 0 {
            return at + others.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    at + s[at..].iter().take_while(|&&b| is_name(b)).count()
}

/// The highest bit of each of eight bytes for which `is_name` is false.
fn others(x: u64) -> u64 {
    const EACH: u64 = 0x0101_0101_0101_0101;
    let low = x & (0x7f * EACH);
    // For bytes below 128 the highest bit says whether they are at least `c`.
    let from = |bytes: u64, c: u8| bytes + (0x80 - u64::from(c)) * EACH;
    let between = |bytes: u64, first: u8, last: u8| from(bytes, first) & !from(bytes, last + 1);
    let is = |c: u8| !((low ^ (u64::from(c) * EACH)) + 0x7f * EACH);
    let letter = between(low | (0x20 * EACH), b'a', b'z');
    !(x | letter | between(low, b'0', b'9') | is(b'-') | is(b'_')) & (0x80 * EACH)
}

#[test]
fn finds_the_end_of_names() {
    for c in 0..=255 {
        for at in 0..8 {
            let mut word = *b"a-Z_0z9A";
            word[at] = c;
            assert_eq!(others(u64::from_le_bytes(word)) != 0, !is_name(c), "{c} at {at}");
        }
    }
}

/// How many spaces `s` starts with, up to eight.
pub fn spaces(s: &[u8]) -> usize {
    match s.get(..8) {
        Some(word) => {
            let x = u64::from_le_bytes(word.try_into().unwrap()) ^ 0x2020_2020_2020_2020;
            x.trailing_zeros() as usize / 8
        }
        None => 0,
    }
}

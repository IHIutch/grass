//! Characters, words, white space and comments.

use super::Parser;
use crate::values::*;

impl<'a> Parser<'_, 'a> {
    #[inline]
    pub(super) fn peek(&self) -> u8 {
        if self.at < self.s.len() {
            self.s[self.at]
        } else {
            0
        }
    }
    #[inline]
    pub(super) fn peek_at(&self, n: usize) -> u8 {
        self.s.get(self.at + n).copied().unwrap_or(0)
    }
    /// Fails at the next character.
    #[cold]
    pub(super) fn err<T>(&self, message: &str) -> R<T> {
        let mut at = self.at.min(self.s.len());
        if self.matched.1 == at && at > 0 {
            // Dart Sass points at the last token of some kinds, if there was
            // nothing after it.
            return self.err_at(message, self.matched.0, at);
        }
        if expects(message) {
            at = before_newlines(self.s, at);
        }
        self.err_at(message, at, at)
    }
    /// Fails on a piece of source.
    #[cold]
    pub(super) fn err_at<T>(&self, message: &str, start: usize, end: usize) -> R<T> {
        error_at(message, Marks::at(self.span(start, end)))
    }
    /// Fails on what was read since `start`.
    #[cold]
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
    pub(super) fn expect(&mut self, c: u8) -> R<()> {
        if self.peek() != c {
            return self.err(&format!("expected \"{}\".", c as char));
        }
        self.at += 1;
        Ok(())
    }

    /// Skips whitespace and comments.
    #[inline]
    pub(super) fn ws(&mut self) -> R<()> {
        loop {
            let c = self.peek();
            if is_space(c) {
                if self.indent.line && is_newline(c) {
                    return Ok(());
                }
                self.at += 1 + spaces(&self.s[self.at + 1..]);
            } else if c == b'/' && matches!(self.peek_at(1), b'/' | b'*') {
                if self.plain && self.in_expression && self.peek_at(1) == b'/' {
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
            self.at += memchr(b'\n', &self.s[self.at..]);
            if self.indent.on {
                let comment = &self.s[self.matched.0..self.at];
                self.at = self.matched.0 + comment.iter().position(|&c| is_newline(c)).unwrap_or(comment.len());
            }
            if self.plain {
                return self.err_from("Silent comments aren't allowed in plain CSS.", self.matched.0);
            }
            return Ok(());
        }
        self.at += 2;
        loop {
            self.at += memchr(b'*', &self.s[self.at..]);
            if self.at >= self.s.len() {
                return self.err("expected more input.");
            }
            self.at += 1;
            if self.peek() == b'/' {
                self.at += 1;
                return Ok(());
            }
        }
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
    #[cold]
    pub(super) fn no_ident<T>(&mut self) -> R<T> {
        self.at += usize::from(self.peek() == b'-');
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

    #[inline]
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
    #[cold]
    #[inline(never)]
    pub(super) fn escaped_name(&mut self, starts: bool) -> R<u32> {
        let mut text = String::new();
        loop {
            let n = name_len(&self.s[self.at..]);
            text.push_str(&self.src[self.at..self.at + n]);
            self.at += n;
            if self.peek() != b'\\' {
                return Ok(self.v.intern(&text));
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

    /// Skips the rest of a name.
    pub(super) fn skip_name(&mut self) -> R<()> {
        loop {
            self.at += name_len(&self.s[self.at..]);
            if self.peek() != b'\\' {
                return Ok(());
            }
            self.escape(&mut String::new(), false)?;
        }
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
        let start = self.at;
        let Some(end) = self.word_end(start, word) else {
            return self.err(&format!("Expected \"{word}\"."));
        };
        self.at = end;
        if is_name(self.peek()) || self.peek() == b'\\' {
            return self.err_at(&format!("Expected \"{word}\""), start, start);
        }
        Ok(())
    }

    /// Whether an expression may start here.
    pub(super) fn starts_expression(&self) -> bool {
        match self.peek() {
            b'.' => self.peek_at(1) != b'.',
            b'!' => {
                let next = self.peek_at(1);
                self.letter_at(1, "i") || is_space(next) || self.at + 1 >= self.s.len()
            }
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
        (!is_name(next) && !matches!(next, b'#' | b'\\')).then_some(end - self.at)
    }
}

/// How many name characters `s` starts with. Works on eight bytes at a time,
/// because a loop over single bytes ends in a mispredicted branch.
#[inline]
pub fn name_len(s: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x80 * ONES;
    // The high bit of each byte that is at least `from`, for bytes below 128.
    let at_least = |x: u64, from: u8| x + (0x80 - u64::from(from)) * ONES;
    let mut i = 0;
    while let Some(word) = s.get(i..i + 8) {
        let x = u64::from_le_bytes(word.try_into().unwrap());
        let low = x & !HIGH;
        let letter = low | (0x20 * ONES);
        let letters = at_least(letter, b'a') & !at_least(letter, b'z' + 1);
        let digits = at_least(low, b'0') & !at_least(low, b'9' + 1);
        let other = |c: u8| !at_least(low ^ (u64::from(c) * ONES), 1);
        let stop = !(letters | digits | other(b'-') | other(b'_') | x) & HIGH;
        if stop != 0 {
            return i + stop.trailing_zeros() as usize / 8;
        }
        i += 8;
    }
    s[i..].iter().position(|&b| !is_name(b)).map_or(s.len(), |n| i + n)
}

/// How many spaces `s` starts with, up to eight.
#[inline]
pub fn spaces(s: &[u8]) -> usize {
    match s.get(..8) {
        Some(word) => {
            let x = u64::from_le_bytes(word.try_into().unwrap()) ^ 0x2020_2020_2020_2020;
            x.trailing_zeros() as usize / 8
        }
        None => 0,
    }
}

/// Offset of `needle`, or the length if absent.
#[inline]
pub fn memchr(needle: u8, s: &[u8]) -> usize {
    let pattern = u64::from(needle) * 0x0101_0101_0101_0101;
    let mut i = 0;
    while i + 8 <= s.len() {
        let x = u64::from_le_bytes(s[i..i + 8].try_into().unwrap()) ^ pattern;
        let hit = x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080;
        if hit != 0 {
            return i + hit.trailing_zeros() as usize / 8;
        }
        i += 8;
    }
    s[i..].iter().position(|&b| b == needle).map_or(s.len(), |p| i + p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_end_of_a_name() {
        for c in 0..=255u8 {
            for at in 0..10 {
                let mut s = *b"aZ09-_\xc3\xa9zz";
                s[at] = c;
                let expected = s.iter().position(|&b| !is_name(b)).unwrap_or(s.len());
                assert_eq!(name_len(&s), expected, "{s:?}");
            }
        }
    }
}

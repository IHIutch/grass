//! Selectors as ids: a simple selector is an interned id, a complex selector
//! a run of 32-bit tokens, a list a run of complex selectors.

use crate::base::*;
use crate::value::*;
use crate::Engine;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum SimpleKind {
    Class,
    Id,
    Type,
    Universal,
    Placeholder,
    Attr,
    PseudoClass,
    PseudoElement,
    /// `&`, with the text after it if any.
    Parent,
}

#[derive(Clone, Copy)]
pub struct Simple {
    /// Exactly what is printed, for example `.a` or `:hover`.
    pub text: u32,
    pub kind: SimpleKind,
    /// The selector argument of `:not()` and similar, or NONE.
    pub inner: u32,
}

/// Tokens at or above this are combinators: COMB | the character.
pub const COMB: u32 = 0xffff_ff00;
pub const DESC: u32 = COMB | b' ' as u32;

#[derive(Clone, Copy)]
pub struct Complex {
    pub start: u32,
    pub len: u32,
    pub line_break: bool,
    /// Contains a placeholder, so it is never printed.
    pub hidden: bool,
}

#[derive(Clone, Copy)]
pub struct Sel {
    pub start: u32,
    pub len: u32,
    pub has_parent: bool,
    /// Every complex selector is hidden.
    pub hidden: bool,
    pub any_hidden: bool,
}

pub struct Sels {
    pub simples: Vec<Simple>,
    pub by_text: Col<u32>,
    pub tokens: Vec<u32>,
    pub complexes: Vec<Complex>,
    pub lists: Vec<Sel>,
    /// Empty vectors to use again.
    pool: Vec<Vec<u32>>,
    /// Text id to parsed selector.
    pub parsed: Col<u32>,
}

impl Default for Sels {
    fn default() -> Self {
        Self::new()
    }
}

impl Sels {
    pub fn new() -> Self {
        Sels {
            simples: Vec::with_capacity(1024),
            by_text: Col::new(NONE),
            tokens: Vec::with_capacity(8192),
            complexes: Vec::with_capacity(4096),
            lists: Vec::with_capacity(4096),
            pool: Vec::new(),
            parsed: Col::new(NONE),
        }
    }

    pub fn tokens_of(&self, c: Complex) -> &[u32] {
        &self.tokens[c.start as usize..(c.start + c.len) as usize]
    }

    pub fn complexes_of(&self, sel: u32) -> &[Complex] {
        let s = self.lists[sel as usize];
        &self.complexes[s.start as usize..(s.start + s.len) as usize]
    }

    /// Ends a complex selector whose tokens were pushed from `start`.
    fn close_complex(&mut self, start: usize, line_break: bool) -> Complex {
        let mut hidden = false;
        for &t in &self.tokens[start..] {
            if t < COMB {
                hidden |= self.simples[t as usize].kind == SimpleKind::Placeholder;
            }
        }
        Complex { start: start as u32, len: (self.tokens.len() - start) as u32, line_break, hidden }
    }

    fn close_list(&mut self, start: usize) -> u32 {
        let mut sel = Sel {
            start: start as u32,
            len: (self.complexes.len() - start) as u32,
            has_parent: false,
            hidden: true,
            any_hidden: false,
        };
        for c in &self.complexes[start..] {
            sel.hidden &= c.hidden;
            sel.any_hidden |= c.hidden;
            sel.has_parent |= self.tokens_of(*c).iter().any(|&t| {
                t < COMB && {
                    let s = &self.simples[t as usize];
                    s.kind == SimpleKind::Parent
                        || s.inner != NONE && self.lists[s.inner as usize].has_parent
                }
            });
        }
        self.lists.push(sel);
        self.lists.len() as u32 - 1
    }

    /// Builds a list from complexes given as token vectors.
    pub fn build(&mut self, complexes: &[(Vec<u32>, bool)]) -> u32 {
        let mut done = Vec::with_capacity(complexes.len());
        for (tokens, line_break) in complexes {
            let start = self.tokens.len();
            self.tokens.extend_from_slice(tokens);
            done.push(self.close_complex(start, *line_break));
        }
        let start = self.complexes.len();
        self.complexes.extend(done);
        self.close_list(start)
    }
}

struct P<'s> {
    text: &'s str,
    s: &'s [u8],
    at: usize,
}

impl P<'_> {
    fn peek(&self) -> u8 {
        self.s.get(self.at).copied().unwrap_or(0)
    }
    /// Skips whitespace and comments; reports whether a newline was among it.
    fn space(&mut self) -> bool {
        let mut newline = false;
        loop {
            match self.peek() {
                b'\n' => newline = true,
                b' ' | b'\t' | b'\r' | 0x0c => {}
                b'/' if self.s.get(self.at + 1) == Some(&b'*') => {
                    self.at += 2;
                    while self.at < self.s.len() && !self.s[self.at..].starts_with(b"*/") {
                        self.at += 1;
                    }
                    self.at += 1;
                }
                _ => return newline,
            }
            self.at += 1;
        }
    }
    fn ident(&mut self) -> R<(usize, usize)> {
        let start = self.at;
        while self.at < self.s.len() {
            let c = self.s[self.at];
            if c == b'\\' {
                match self.s.get(self.at + 1) {
                    Some(n) if !n.is_ascii_hexdigit() && !is_space(*n) => self.at += 2,
                    _ => return unsupported("hex escapes in selectors"),
                }
            } else if is_name(c) {
                self.at += 1;
            } else {
                break;
            }
        }
        let first = self.s.get(start).copied().unwrap_or(0);
        let second = self.s.get(start + 1).copied().unwrap_or(0);
        let ok = is_name_start(first)
            || first == b'\\'
            || first == b'-' && (is_name_start(second) || matches!(second, b'-' | b'\\'));
        if !ok || self.at == start {
            return unsupported("this selector: expected an identifier");
        }
        Ok((start, self.at))
    }
}

/// Pseudo-classes whose argument is a selector list.
fn takes_selector(name: &str) -> bool {
    matches!(
        unvendor(name),
        "not" | "is" | "matches" | "where" | "current" | "any" | "has" | "host" | "host-context" | "slotted"
    )
}

/// `even`, `odd`, `3`, `n`, `-2n+1` and so on, without spaces.
fn is_an_plus_b(s: &str) -> bool {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    if matches!(s, "even" | "odd") {
        return true;
    }
    match s.split_once('n') {
        Some((a, "")) => digits(a),
        Some((a, b)) => digits(a) && b.strip_prefix(['+', '-']).is_some_and(|b| !b.is_empty() && digits(b)),
        None => !s.is_empty() && digits(s),
    }
}

pub fn unvendor(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() < 2 || b[0] != b'-' || b[1] == b'-' {
        return name;
    }
    name[1..].find('-').map_or(name, |i| &name[i + 2..])
}

impl<'a> Engine<'a> {
    pub fn simple(&mut self, text: &str, kind: SimpleKind, inner: u32) -> u32 {
        let text = self.strs.intern(text);
        self.simple_id(text, kind, inner)
    }

    /// For text that lives as long as the compile.
    fn simple_static(&mut self, text: &'a str, kind: SimpleKind, inner: u32) -> u32 {
        let text = self.strs.intern_static(text);
        self.simple_id(text, kind, inner)
    }

    fn simple_id(&mut self, text: u32, kind: SimpleKind, inner: u32) -> u32 {
        let known = self.sels.by_text.get(text);
        if known != NONE {
            return known;
        }
        let id = self.sels.simples.len() as u32;
        self.sels.simples.push(Simple { text, kind, inner });
        self.sels.by_text.set(text, id);
        id
    }

    pub fn simple_text(&self, simple: u32) -> &'a str {
        self.strs.get(self.sels.simples[simple as usize].text)
    }

    /// Parses selector text. Equal text parses once per compile.
    pub fn parse_selector(&mut self, text: u32) -> R<u32> {
        let known = self.sels.parsed.get(text);
        if known != NONE {
            return Ok(known);
        }
        let s = self.strs.get(text);
        let b = s.as_bytes();
        // One plain class, the commonest interpolated selector.
        let sel = if b.len() > 1 && b[0] == b'.' && is_name_start(b[1]) && b[2..].iter().all(|&c| is_name(c)) {
            let id = self.simple_id(text, SimpleKind::Class, NONE);
            let start = self.sels.tokens.len() as u32;
            self.sels.tokens.push(id);
            self.sels.complexes.push(Complex { start, len: 1, line_break: false, hidden: false });
            self.sels.lists.push(Sel {
                start: self.sels.complexes.len() as u32 - 1,
                len: 1,
                has_parent: false,
                hidden: false,
                any_hidden: false,
            });
            self.sels.lists.len() as u32 - 1
        } else {
            let mut p = P { text: s, s: b, at: 0 };
            let sel = self.selector_list(&mut p)?;
            if p.at < b.len() {
                return error(format!("expected selector in \"{s}\"."));
            }
            sel
        };
        self.sels.parsed.set(text, sel);
        Ok(sel)
    }

    fn selector_list(&mut self, p: &mut P<'a>) -> R<u32> {
        let mut line = p.at;
        p.space();
        let first = self.complex_selector(p, false)?;
        p.space();
        if p.peek() != b',' {
            let start = self.sels.complexes.len();
            self.sels.complexes.push(first);
            return Ok(self.sels.close_list(start));
        }
        let mut done = vec![first];
        while p.peek() == b',' {
            p.at += 1;
            p.space();
            if p.at == p.s.len() || p.peek() == b',' {
                return unsupported("empty selector in a selector list");
            }
            // On another line than the selector before it.
            let line_break = p.s[line..p.at].contains(&b'\n');
            if line_break {
                line = p.at;
            }
            let c = self.complex_selector(p, line_break)?;
            done.push(c);
            p.space();
        }
        let start = self.sels.complexes.len();
        self.sels.complexes.extend(done);
        Ok(self.sels.close_list(start))
    }

    fn complex_selector(&mut self, p: &mut P<'a>, line_break: bool) -> R<Complex> {
        // Nested selectors in pseudo arguments push tokens too, so collect
        // here and store at the end.
        let mut tokens = self.sels.pool.pop().unwrap_or_default();
        let mut pending = 0u32;
        loop {
            p.space();
            match p.peek() {
                c @ (b'>' | b'+' | b'~') => {
                    if pending > COMB && pending != DESC {
                        return unsupported("several combinators in a row");
                    }
                    pending = COMB | u32::from(c);
                    p.at += 1;
                }
                0 | b',' | b')' => break,
                _ => {
                    if pending != 0 {
                        tokens.push(pending);
                    }
                    self.compound_selector(p, &mut tokens)?;
                    pending = DESC;
                }
            }
        }
        if pending != 0 && pending != DESC {
            return unsupported("a selector that ends with a combinator");
        }
        if tokens.is_empty() {
            return unsupported("this selector: expected a selector");
        }
        let start = self.sels.tokens.len();
        put_ids(&mut self.sels.tokens, &tokens);
        tokens.clear();
        self.sels.pool.push(tokens);
        Ok(self.sels.close_complex(start, line_break))
    }

    fn compound_selector(&mut self, p: &mut P<'a>, tokens: &mut Vec<u32>) -> R<()> {
        let first = p.at;
        loop {
            let start = p.at;
            let c = p.peek();
            let id = match c {
                b'.' | b'%' | b'#' => {
                    p.at += 1;
                    p.ident()?;
                    let kind = match c {
                        b'.' => SimpleKind::Class,
                        b'%' => SimpleKind::Placeholder,
                        _ => SimpleKind::Id,
                    };
                    self.simple_static(&p.text[start..p.at], kind, NONE)
                }
                b'&' => {
                    if start != first {
                        return error("\"&\" may only used at the beginning of a compound selector.");
                    }
                    p.at += 1;
                    while is_name(p.peek()) || p.peek() == b'\\' {
                        p.at += 1;
                    }
                    self.simple_static(&p.text[start..p.at], SimpleKind::Parent, NONE)
                }
                b'[' => self.attribute_selector(p)?,
                b':' => self.pseudo_selector(p)?,
                b'*' if start == first => {
                    p.at += 1;
                    if p.peek() == b'|' {
                        return unsupported("namespaces in selectors");
                    }
                    self.simple("*", SimpleKind::Universal, NONE)
                }
                _ if start == first => {
                    p.ident()?;
                    if p.peek() == b'|' {
                        return unsupported("namespaces in selectors");
                    }
                    self.simple_static(&p.text[start..p.at], SimpleKind::Type, NONE)
                }
                b'*' | b'|' => return error("expected selector."),
                _ if is_name(c) => return unsupported("this selector"),
                _ => break,
            };
            tokens.push(id);
        }
        Ok(())
    }

    fn attribute_selector(&mut self, p: &mut P<'a>) -> R<u32> {
        p.at += 1;
        p.space();
        let (s, e) = p.ident()?;
        let mut out = b"[".to_vec();
        out.extend_from_slice(&p.s[s..e]);
        p.space();
        if p.peek() == b'|' && p.s.get(p.at + 1) != Some(&b'=') {
            return unsupported("namespaces in selectors");
        }
        if p.peek() != b']' {
            if p.peek() != b'=' {
                if !matches!(p.peek(), b'~' | b'|' | b'^' | b'$' | b'*') {
                    return error("expected \"]\".");
                }
                out.push(p.peek());
                p.at += 1;
            }
            if p.peek() != b'=' {
                return error("expected \"=\".");
            }
            out.push(b'=');
            p.at += 1;
            p.space();
            let quote = p.peek();
            if quote == b'"' || quote == b'\'' {
                p.at += 1;
                let start = p.at;
                while p.peek() != quote {
                    if p.at >= p.s.len() {
                        return error("Expected quote.");
                    }
                    if p.peek() == b'\\' {
                        return unsupported("escapes in attribute selectors");
                    }
                    p.at += 1;
                }
                let value = std::str::from_utf8(&p.s[start..p.at]).unwrap();
                p.at += 1;
                let mut q = P { text: value, s: value.as_bytes(), at: 0 };
                let identifier = q.ident().is_ok() && q.at == value.len();
                if identifier && !value.starts_with("--") {
                    put(&mut out, value.as_bytes());
                } else {
                    write_quoted(&mut out, value);
                }
            } else {
                let (s, e) = p.ident()?;
                out.extend_from_slice(&p.s[s..e]);
            }
            p.space();
            if p.peek().is_ascii_alphabetic() {
                out.push(b' ');
                out.push(p.peek());
                p.at += 1;
                p.space();
            }
        }
        if p.peek() != b']' {
            return error("expected \"]\".");
        }
        p.at += 1;
        out.push(b']');
        let text = String::from_utf8(out).unwrap();
        Ok(self.simple(&text, SimpleKind::Attr, NONE))
    }

    fn pseudo_selector(&mut self, p: &mut P<'a>) -> R<u32> {
        let start = p.at;
        p.at += 1;
        let element = p.peek() == b':';
        if element {
            p.at += 1;
        }
        let (s, e) = p.ident()?;
        let name = &p.text[s..e];
        let kind = if element || matches!(name, "before" | "after" | "first-line" | "first-letter") {
            SimpleKind::PseudoElement
        } else {
            SimpleKind::PseudoClass
        };
        if p.peek() != b'(' {
            return Ok(self.simple_static(&p.text[start..e], kind, NONE));
        }
        p.at += 1;
        p.space();
        let mut text = String::from_utf8_lossy(&p.s[start..e]).into_owned();
        text.push('(');
        let mut inner = NONE;
        if takes_selector(name) {
            inner = self.selector_list(p)?;
            if unvendor(name) != "has"
                && self.sels.complexes_of(inner).iter().any(|c| self.sels.tokens[c.start as usize] >= COMB)
            {
                return unsupported("a combinator at the start of a pseudo-class argument");
            }
            if self.sels.complexes_of(inner).iter().any(|c| c.line_break) {
                return unsupported("a line break inside a pseudo-class argument");
            }
            let mut buf = Vec::new();
            self.write_selector(&mut buf, inner, None);
            text.push_str(std::str::from_utf8(&buf).unwrap());
        } else if matches!(unvendor(name), "nth-child" | "nth-last-child") {
            // an+b, printed without spaces, then maybe `of <selector>`.
            let from = text.len();
            while p.at < p.s.len() && p.peek() != b')' {
                let c = p.peek();
                if is_space(c) {
                    p.space();
                    if p.s[p.at..].starts_with(b"of ") {
                        return unsupported("nth-child(... of ...)");
                    }
                    continue;
                }
                if !c.is_ascii_alphanumeric() && c != b'+' && c != b'-' {
                    return error("Expected \"n\".");
                }
                text.push(c as char);
                p.at += 1;
            }
            if !is_an_plus_b(&text[from..]) {
                return unsupported("this nth-child argument");
            }
        } else {
            let mut depth = 0;
            while p.at < p.s.len() && (depth > 0 || p.peek() != b')') {
                match p.peek() {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    b'\\' | b'"' | b'\'' | b'\n' | b'\r' => {
                        return unsupported("quotes or line breaks in pseudo-class arguments")
                    }
                    // Runs of spaces shrink to the last one.
                    b' ' | b'\t' if p.s.get(p.at + 1).is_some_and(|&b| is_space(b)) => {
                        p.at += 1;
                        continue;
                    }
                    _ => {}
                }
                let from = p.at;
                p.at += 1;
                while p.at < p.s.len() && p.s[p.at] >= 0x80 {
                    p.at += 1;
                }
                text.push_str(&p.text[from..p.at]);
            }
            text.truncate(text.trim_end().len());
        }
        p.space();
        if p.peek() != b')' {
            return error("expected \")\".");
        }
        p.at += 1;
        text.push(')');
        Ok(self.simple(&text, kind, inner))
    }

    // ---- parents --------------------------------------------------------

    /// Replaces `&` with `parent`, or nests below it if there is no `&`.
    /// A selector with `&` takes only its parent's line breaks.
    pub fn resolve_selector(&mut self, sel: u32, parent: u32, implicit: bool) -> R<u32> {
        let info = self.sels.lists[sel as usize];
        if parent == NONE {
            if info.has_parent {
                return unsupported("& at the top level");
            }
            if self.sels.complexes_of(sel).iter().any(|c| self.sels.tokens[c.start as usize] >= COMB) {
                return unsupported("a top-level selector that starts with a combinator");
            }
            return Ok(sel);
        }
        if !info.has_parent && !implicit {
            return Ok(sel);
        }
        let parents = self.sels.lists[parent as usize];
        let mut done: Vec<Complex> = Vec::with_capacity((info.len * parents.len) as usize);
        // Where the results of each complex selector end in `done`.
        let mut counts: Vec<usize> = Vec::with_capacity(info.len as usize);
        for i in info.start..info.start + info.len {
            let c = self.sels.complexes[i as usize];
            let (from, to) = (c.start as usize, (c.start + c.len) as usize);
            let has_parent = info.has_parent && self.sels.tokens[from..to].iter().any(|&t| self.has_parent(t));
            if !has_parent {
                if !implicit {
                    done.push(c);
                    counts.push(done.len());
                    continue;
                }
                for j in parents.start..parents.start + parents.len {
                    let p = self.sels.complexes[j as usize];
                    let start = self.sels.tokens.len();
                    put_own(&mut self.sels.tokens, p.start as usize..(p.start + p.len) as usize);
                    if self.sels.tokens[from] < COMB {
                        self.sels.tokens.push(DESC);
                    }
                    put_own(&mut self.sels.tokens, from..to);
                    done.push(Complex {
                        start: start as u32,
                        len: (self.sels.tokens.len() - start) as u32,
                        line_break: c.line_break || p.line_break,
                        hidden: c.hidden || p.hidden,
                    });
                }
                counts.push(done.len());
                continue;
            }
            let first = self.sels.tokens[from];
            if first < COMB
                && self.sels.simples[first as usize].kind == SimpleKind::Parent
                && !self.sels.tokens[from + 1..to].iter().any(|&t| self.has_parent(t))
            {
                // `&` once, at the start: the common `&:hover` and `&-suffix`.
                for j in parents.start..parents.start + parents.len {
                    let p = self.sels.complexes[j as usize];
                    let start = self.sels.tokens.len();
                    put_own(&mut self.sels.tokens, p.start as usize..(p.start + p.len) as usize);
                    self.apply_suffix(first)?;
                    put_own(&mut self.sels.tokens, from + 1..to);
                    done.push(self.sels.close_complex(start, p.line_break));
                }
                counts.push(done.len());
                continue;
            }
            // General case: every `&` multiplies the results.
            let tokens = self.sels.tokens[from..to].to_vec();
            let mut results: Vec<(Vec<u32>, bool)> = vec![(Vec::new(), false)];
            for t in tokens {
                if !self.has_parent(t) {
                    results.iter_mut().for_each(|r| r.0.push(t));
                } else if self.sels.simples[t as usize].kind == SimpleKind::Parent {
                    let mut next = Vec::with_capacity(results.len() * parents.len as usize);
                    for (tokens, line_break) in &results {
                        for j in parents.start..parents.start + parents.len {
                            let p = self.sels.complexes[j as usize];
                            let start = self.sels.tokens.len();
                            self.sels.tokens.extend_from_slice(tokens);
                            put_own(&mut self.sels.tokens, p.start as usize..(p.start + p.len) as usize);
                            self.apply_suffix(t)?;
                            next.push((self.sels.tokens.split_off(start), *line_break || p.line_break));
                        }
                    }
                    results = next;
                } else {
                    let simple = self.sels.simples[t as usize];
                    let inner = self.resolve_selector(simple.inner, parent, false)?;
                    if self.sels.complexes_of(inner).iter().any(|c| c.line_break) {
                        return unsupported("a line break inside a pseudo-class argument");
                    }
                    let old = self.strs.get(simple.text);
                    let mut text = old.as_bytes()[..=old.find('(').unwrap()].to_vec();
                    self.write_selector(&mut text, inner, None);
                    text.push(b')');
                    let id = self.simple(std::str::from_utf8(&text).unwrap(), simple.kind, inner);
                    results.iter_mut().for_each(|r| r.0.push(id));
                }
            }
            for (tokens, line_break) in results {
                let start = self.sels.tokens.len();
                self.sels.tokens.extend_from_slice(&tokens);
                done.push(self.sels.close_complex(start, line_break));
            }
            counts.push(done.len());
        }
        let start = self.sels.complexes.len();
        if counts.len() == 1 {
            self.sels.complexes.extend(done);
        } else {
            // The first result of each, then the second of each, and so on.
            let mut round = 0;
            while self.sels.complexes.len() - start < done.len() {
                let mut from = 0;
                for &to in &counts {
                    if from + round < to {
                        self.sels.complexes.push(done[from + round]);
                    }
                    from = to;
                }
                round += 1;
            }
        }
        Ok(self.sels.close_list(start))
    }

    fn has_parent(&self, token: u32) -> bool {
        token < COMB && {
            let s = &self.sels.simples[token as usize];
            s.kind == SimpleKind::Parent || s.inner != NONE && self.sels.lists[s.inner as usize].has_parent
        }
    }

    /// Joins the suffix of `&-suffix` to the last simple selector pushed.
    fn apply_suffix(&mut self, parent: u32) -> R<()> {
        let suffix = &self.simple_text(parent)[1..];
        if suffix.is_empty() {
            return Ok(());
        }
        let last = *self.sels.tokens.last().unwrap();
        let simple = self.sels.simples[last as usize];
        let text = self.strs.get(simple.text);
        if matches!(simple.kind, SimpleKind::Universal | SimpleKind::Attr) || text.ends_with(')') {
            return error(format!("Parent \"{text}\" is incompatible with this selector."));
        }
        let id = self.simple(&format!("{text}{suffix}"), simple.kind, NONE);
        *self.sels.tokens.last_mut().unwrap() = id;
        Ok(())
    }

    // ---- text -----------------------------------------------------------

    pub fn sel_invisible(&self, sel: u32) -> bool {
        self.sels.lists[sel as usize].hidden
    }

    fn write_complex(&self, out: &mut Vec<u8>, c: Complex) {
        for (i, &t) in self.sels.tokens_of(c).iter().enumerate() {
            if t < COMB {
                put(out, self.simple_text(t).as_bytes());
            } else if t == DESC {
                out.push(b' ');
            } else {
                if i > 0 {
                    out.push(b' ');
                }
                out.push(t as u8);
                out.push(b' ');
            }
        }
    }

    /// Writes a selector list. With an indentation, line breaks from the
    /// source are kept and hidden selectors dropped.
    pub fn write_selector(&self, out: &mut Vec<u8>, sel: u32, depth: Option<usize>) {
        let mut first = true;
        for &c in self.sels.complexes_of(sel) {
            if depth.is_some() && c.hidden {
                continue;
            }
            if !first {
                out.push(b',');
                if let (true, Some(depth)) = (c.line_break, depth) {
                    out.push(b'\n');
                    crate::out::indent(out, depth);
                } else {
                    out.push(b' ');
                }
            }
            first = false;
            self.write_complex(out, c);
        }
    }

    pub fn write_rule_selector(&self, out: &mut Vec<u8>, sel: u32, depth: usize) -> R<()> {
        for &c in self.sels.complexes_of(sel) {
            for &t in self.sels.tokens_of(c) {
                if t < COMB {
                    let inner = self.sels.simples[t as usize].inner;
                    if inner != NONE && self.sels.lists[inner as usize].any_hidden {
                        return unsupported("a placeholder inside a pseudo-class");
                    }
                }
            }
        }
        self.write_selector(out, sel, Some(depth));
        Ok(())
    }

    /// The value of `&`: a comma list of space lists of strings.
    pub fn selector_value(&mut self, sel: u32) -> V {
        let complexes: Vec<Complex> = self.sels.complexes_of(sel).to_vec();
        let mut items = Vec::with_capacity(complexes.len());
        for c in complexes {
            let (mut parts, mut compound) = (Vec::new(), String::new());
            for t in self.sels.tokens_of(c).to_vec() {
                if t < COMB {
                    compound.push_str(self.simple_text(t));
                    continue;
                }
                parts.push(self.str(false, &compound));
                compound.clear();
                if t != DESC {
                    parts.push(self.str(false, &char::from(t as u8).to_string()));
                }
            }
            parts.push(self.str(false, &compound));
            items.push(self.list(&parts, Sep::Space, false));
        }
        self.list(&items, Sep::Comma, false)
    }
}

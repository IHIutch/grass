//! Selectors as ids: a simple selector is an interned id, a complex selector
//! a run of 32-bit tokens, a list a run of complex selectors.

use crate::values::*;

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
    /// The one that stands for all that are equal to this. Line breaks do not
    /// count, and `:before` equals `::before`.
    pub same: u32,
    /// Matches only what a placeholder matches, so it is never printed.
    hidden: bool,
}

/// How to write a selector.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// All of it, in one line for each part that had its own.
    Whole,
    /// What is printed at this depth: without hidden selectors.
    Printed(usize),
    /// What is printed in compressed CSS.
    Short,
}

/// Tokens at or above this are combinators: COMB | the character.
pub const COMB: u32 = 0xffff_ff00;
pub const DESC: u32 = COMB | b' ' as u32;

#[derive(Clone, Copy)]
pub struct Complex {
    pub start: u32,
    pub len: u32,
    pub line_break: bool,
    /// Contains something that is never printed, such as a placeholder.
    pub hidden: bool,
}

#[derive(Clone, Copy)]
struct Sel {
    start: u32,
    len: u32,
    has_parent: bool,
    /// Every complex selector is hidden.
    hidden: bool,
    /// Its text is not what is printed, because a part is hidden or because the
    /// lines in an argument have to be indented.
    rewritten: bool,
}

pub struct Sels {
    simples: Vec<Simple>,
    by_text: Col<u32>,
    tokens: Vec<u32>,
    complexes: Vec<Complex>,
    lists: Vec<Sel>,
    /// Empty vectors to use again.
    pool: Vec<Vec<u32>>,
    /// Text id to parsed selector.
    parsed: Col<u32>,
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

    /// How many simple selectors and selector lists there are.
    pub fn counts(&self) -> (usize, usize) {
        (self.simples.len(), self.lists.len())
    }

    pub fn simple_at(&self, id: u32) -> Simple {
        self.simples[id as usize]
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
                hidden |= self.simples[t as usize].hidden;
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
            rewritten: false,
        };
        for c in &self.complexes[start..] {
            sel.hidden &= c.hidden;
            sel.rewritten |= c.hidden || c.line_break;
            for &t in self.tokens_of(*c).iter().filter(|&&t| t < COMB) {
                let s = &self.simples[t as usize];
                sel.has_parent |= s.kind == SimpleKind::Parent;
                if s.inner != NONE {
                    sel.has_parent |= self.lists[s.inner as usize].has_parent;
                    sel.rewritten |= self.lists[s.inner as usize].rewritten;
                }
            }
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
    #[cold]
    fn err<T>(&self, message: &str) -> R<T> {
        error_in(self.text, self.at, self.at, message)
    }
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
    /// Skips an escape that stays as it is. Dart Sass writes the others in
    /// another way: letters without the backslash, for example.
    fn escape(&mut self) -> R<()> {
        match self.s.get(self.at + 1) {
            Some(&c) if c.is_ascii_punctuation() && !is_name(c) => self.at += 2,
            _ => return unsupported("this escape in a selector"),
        }
        Ok(())
    }
    fn ident(&mut self) -> R<(usize, usize)> {
        let start = self.at;
        while self.at < self.s.len() {
            let c = self.s[self.at];
            if c == b'\\' {
                self.escape()?;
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

impl Sels {
    pub fn simple<'a>(&mut self, v: &mut Values<'a>, text: &str, kind: SimpleKind, inner: u32) -> u32 {
        let id = v.intern(text);
        let id = self.simple_id(id, kind, inner);
        if inner != NONE && self.simples[id as usize].same == id {
            self.compare_argument(v, id, text);
        } else if kind == SimpleKind::PseudoElement {
            self.compare_element(v, id, text);
        }
        id
    }

    /// For text that lives as long as the compile. Not for selectors with an
    /// argument.
    fn simple_static<'a>(&mut self, v: &mut Values<'a>, text: &'a str, kind: SimpleKind) -> u32 {
        let id = v.intern_static(text);
        let id = self.simple_id(id, kind, NONE);
        if kind == SimpleKind::PseudoElement {
            self.compare_element(v, id, text);
        }
        id
    }

    /// Notes what a pseudo-element with one colon is equal to.
    fn compare_element(&mut self, v: &mut Values, id: u32, text: &str) {
        if !text.starts_with("::") && self.simples[id as usize].same == id {
            let inner = self.simples[id as usize].inner;
            self.simples[id as usize].same = self.simple(v, &format!(":{text}"), SimpleKind::PseudoElement, inner);
        }
    }

    /// Notes what a selector with an argument is equal to, and whether it is
    /// printed.
    fn compare_argument(&mut self, v: &mut Values, id: u32, text: &str) {
        let inner = self.simples[id as usize].inner;
        self.simples[id as usize].hidden = self.lists[inner as usize].hidden && !text.starts_with(":not(");
        let plain = |&t: &u32| t >= COMB || self.simples[t as usize].same == t;
        let complexes = self.complexes_of(inner);
        // The first one never starts a line.
        let breaks = complexes.iter().skip(1).any(|c| c.line_break);
        if !breaks && complexes.iter().all(|&c| self.tokens_of(c).iter().all(plain)) {
            return;
        }
        let complexes: Vec<(Vec<u32>, bool)> = complexes.iter().map(|&c| {
            let same = |&t: &u32| if t < COMB { self.simples[t as usize].same } else { t };
            (self.tokens_of(c).iter().map(same).collect(), false)
        }).collect();
        let inner = self.build(&complexes);
        self.simples[id as usize].same = self.simple_with(v, id, inner);
    }

    /// The simple selector `s` with another argument.
    pub fn simple_with(&mut self, v: &mut Values, s: u32, inner: u32) -> u32 {
        let simple = self.simples[s as usize];
        let old = v.text(simple.text);
        let mut text = old.as_bytes()[..=old.find('(').unwrap()].to_vec();
        self.write_selector(v, &mut text, inner, Layout::Whole);
        text.push(b')');
        self.simple(v, std::str::from_utf8(&text).unwrap(), simple.kind, inner)
    }

    fn simple_id(&mut self, text: u32, kind: SimpleKind, inner: u32) -> u32 {
        let known = self.by_text.get(text);
        if known != NONE {
            return known;
        }
        let id = self.simples.len() as u32;
        self.simples.push(Simple { text, kind, inner, same: id, hidden: kind == SimpleKind::Placeholder });
        self.by_text.set(text, id);
        id
    }

    pub fn simple_text<'a>(&self, v: &Values<'a>, simple: u32) -> &'a str {
        v.text(self.simples[simple as usize].text)
    }

    /// Parses selector text. Equal text parses once per compile.
    pub fn parse_selector<'a>(&mut self, v: &mut Values<'a>, text: u32) -> R<u32> {
        let known = self.parsed.get(text);
        if known != NONE {
            return Ok(known);
        }
        let s = v.text(text);
        let b = s.as_bytes();
        // One plain class, the commonest interpolated selector.
        let sel = if b.len() > 1 && b[0] == b'.' && is_name_start(b[1]) && b[2..].iter().all(|&c| is_name(c)) {
            let id = self.simple_id(text, SimpleKind::Class, NONE);
            let start = self.tokens.len() as u32;
            self.tokens.push(id);
            self.complexes.push(Complex { start, len: 1, line_break: false, hidden: false });
            self.lists.push(Sel {
                start: self.complexes.len() as u32 - 1,
                len: 1,
                has_parent: false,
                hidden: false,
                rewritten: false,
            });
            self.lists.len() as u32 - 1
        } else {
            let mut p = P { text: s, s: b, at: 0 };
            let sel = self.selector_list(v, &mut p)?;
            if p.at < b.len() {
                return p.err("expected selector.");
            }
            sel
        };
        self.parsed.set(text, sel);
        Ok(sel)
    }

    fn selector_list<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>) -> R<u32> {
        let mut line = p.at;
        p.space();
        let first = self.complex_selector(v, p, false)?;
        p.space();
        if p.peek() != b',' {
            let start = self.complexes.len();
            self.complexes.push(first);
            return Ok(self.close_list(start));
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
            let c = self.complex_selector(v, p, line_break)?;
            done.push(c);
            p.space();
        }
        let start = self.complexes.len();
        self.complexes.extend(done);
        Ok(self.close_list(start))
    }

    fn complex_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>, line_break: bool) -> R<Complex> {
        // Nested selectors in pseudo arguments push tokens too, so collect
        // here and store at the end.
        let mut tokens = self.pool.pop().unwrap_or_default();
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
                    self.compound_selector(v, p, &mut tokens)?;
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
        let start = self.tokens.len();
        put_ids(&mut self.tokens, &tokens);
        tokens.clear();
        self.pool.push(tokens);
        Ok(self.close_complex(start, line_break))
    }

    fn compound_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>, tokens: &mut Vec<u32>) -> R<()> {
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
                    self.simple_static(v, &p.text[start..p.at], kind)
                }
                b'&' => {
                    if start != first {
                        return p.err("\"&\" may only used at the beginning of a compound selector.");
                    }
                    p.at += 1;
                    while is_name(p.peek()) || p.peek() == b'\\' {
                        if p.peek() == b'\\' {
                            p.escape()?;
                        } else {
                            p.at += 1;
                        }
                    }
                    self.simple_static(v, &p.text[start..p.at], SimpleKind::Parent)
                }
                b'[' => self.attribute_selector(v, p)?,
                b':' => self.pseudo_selector(v, p)?,
                b'*' if start == first => {
                    p.at += 1;
                    if p.peek() == b'|' {
                        return unsupported("namespaces in selectors");
                    }
                    self.simple(v, "*", SimpleKind::Universal, NONE)
                }
                _ if start == first => {
                    p.ident()?;
                    if p.peek() == b'|' {
                        return unsupported("namespaces in selectors");
                    }
                    self.simple_static(v, &p.text[start..p.at], SimpleKind::Type)
                }
                b'*' => return unsupported("`*` right after another selector"),
                b'|' => return p.err("expected selector."),
                _ if is_name(c) => return unsupported("this selector"),
                _ => break,
            };
            tokens.push(id);
        }
        Ok(())
    }

    fn attribute_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>) -> R<u32> {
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
                    let ended = p.at >= p.s.len();
                    return p.err(if ended { "expected more input." } else { "Expected \"]\"." });
                }
                out.push(p.peek());
                p.at += 1;
            }
            if p.peek() != b'=' {
                return p.err("expected \"=\".");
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
                        return p.err(&format!("Expected {}.", quote as char));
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
                    write_quoted(&mut out, value, Form::Css);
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
            return p.err("expected \"]\".");
        }
        p.at += 1;
        out.push(b']');
        let text = String::from_utf8(out).unwrap();
        Ok(self.simple(v, &text, SimpleKind::Attr, NONE))
    }

    fn pseudo_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>) -> R<u32> {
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
            return Ok(self.simple_static(v, &p.text[start..e], kind));
        }
        p.at += 1;
        p.space();
        let mut text = String::from_utf8_lossy(&p.s[start..e]).into_owned();
        text.push('(');
        let mut inner = NONE;
        if takes_selector(name) {
            inner = self.selector_list(v, p)?;
            if unvendor(name) != "has"
                && self.complexes_of(inner).iter().any(|c| self.tokens[c.start as usize] >= COMB)
            {
                return unsupported("a combinator at the start of a pseudo-class argument");
            }
            let mut buf = Vec::new();
            self.write_selector(v, &mut buf, inner, Layout::Whole);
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
                    return p.err("Expected \"n\".");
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
            if !element {
                text.truncate(text.trim_end().len());
            }
        }
        p.space();
        if p.peek() != b')' {
            return p.err("expected \")\".");
        }
        p.at += 1;
        text.push(')');
        Ok(self.simple(v, &text, kind, inner))
    }

    // ---- parents --------------------------------------------------------

    /// Replaces `&` with `parent`, or nests below it if there is no `&`.
    /// A selector with `&` takes only its parent's line breaks.
    pub fn resolve_selector<'a>(&mut self, v: &mut Values<'a>, sel: u32, parent: u32, implicit: bool) -> R<u32> {
        let resolved = self.resolve(v, sel, parent, implicit)?;
        let starts_with_parent = parent != NONE && implicit && !self.lists[sel as usize].has_parent;
        if !starts_with_parent && self.complexes_of(resolved).iter().any(|c| self.tokens[c.start as usize] >= COMB) {
            return unsupported("a selector that starts with a combinator");
        }
        Ok(resolved)
    }

    fn resolve<'a>(&mut self, v: &mut Values<'a>, sel: u32, parent: u32, implicit: bool) -> R<u32> {
        let info = self.lists[sel as usize];
        if parent == NONE {
            if info.has_parent {
                return unsupported("& at the top level");
            }
            return Ok(sel);
        }
        if !info.has_parent && !implicit {
            return Ok(sel);
        }
        let parents = self.lists[parent as usize];
        let mut done: Vec<Complex> = Vec::with_capacity((info.len * parents.len) as usize);
        // Where the results of each complex selector end in `done`.
        let mut counts: Vec<usize> = Vec::with_capacity(info.len as usize);
        for i in info.start..info.start + info.len {
            let c = self.complexes[i as usize];
            let (from, to) = (c.start as usize, (c.start + c.len) as usize);
            let has_parent = info.has_parent && self.tokens[from..to].iter().any(|&t| self.has_parent(t));
            if !has_parent {
                if !implicit {
                    done.push(c);
                    counts.push(done.len());
                    continue;
                }
                for j in parents.start..parents.start + parents.len {
                    let p = self.complexes[j as usize];
                    let start = self.tokens.len();
                    put_own(&mut self.tokens, p.start as usize..(p.start + p.len) as usize);
                    if self.tokens[from] < COMB {
                        self.tokens.push(DESC);
                    }
                    put_own(&mut self.tokens, from..to);
                    done.push(Complex {
                        start: start as u32,
                        len: (self.tokens.len() - start) as u32,
                        line_break: c.line_break || p.line_break,
                        hidden: c.hidden || p.hidden,
                    });
                }
                counts.push(done.len());
                continue;
            }
            let first = self.tokens[from];
            if first < COMB
                && self.simples[first as usize].kind == SimpleKind::Parent
                && !self.tokens[from + 1..to].iter().any(|&t| self.has_parent(t))
            {
                // `&` once, at the start: the common `&:hover` and `&-suffix`.
                for j in parents.start..parents.start + parents.len {
                    let p = self.complexes[j as usize];
                    let start = self.tokens.len();
                    put_own(&mut self.tokens, p.start as usize..(p.start + p.len) as usize);
                    self.apply_suffix(v, first)?;
                    put_own(&mut self.tokens, from + 1..to);
                    done.push(self.close_complex(start, p.line_break));
                }
                counts.push(done.len());
                continue;
            }
            // General case: every `&` multiplies the results.
            let tokens = self.tokens[from..to].to_vec();
            let mut results: Vec<(Vec<u32>, bool)> = vec![(Vec::new(), false)];
            for t in tokens {
                if !self.has_parent(t) {
                    results.iter_mut().for_each(|r| r.0.push(t));
                } else if self.simples[t as usize].kind == SimpleKind::Parent {
                    let mut next = Vec::with_capacity(results.len() * parents.len as usize);
                    for (tokens, line_break) in &results {
                        for j in parents.start..parents.start + parents.len {
                            let p = self.complexes[j as usize];
                            let start = self.tokens.len();
                            self.tokens.extend_from_slice(tokens);
                            put_own(&mut self.tokens, p.start as usize..(p.start + p.len) as usize);
                            self.apply_suffix(v, t)?;
                            next.push((self.tokens.split_off(start), *line_break || p.line_break));
                        }
                    }
                    results = next;
                } else {
                    let simple = self.simples[t as usize];
                    let inner = self.resolve(v, simple.inner, parent, false)?;
                    let id = self.simple_with(v, t, inner);
                    results.iter_mut().for_each(|r| r.0.push(id));
                }
            }
            for (tokens, line_break) in results {
                let start = self.tokens.len();
                self.tokens.extend_from_slice(&tokens);
                done.push(self.close_complex(start, line_break));
            }
            counts.push(done.len());
        }
        let start = self.complexes.len();
        if counts.len() == 1 {
            self.complexes.extend(done);
        } else {
            // The first result of each, then the second of each, and so on.
            let mut round = 0;
            while self.complexes.len() - start < done.len() {
                let mut from = 0;
                for &to in &counts {
                    if from + round < to {
                        self.complexes.push(done[from + round]);
                    }
                    from = to;
                }
                round += 1;
            }
        }
        Ok(self.close_list(start))
    }

    pub fn has_parent(&self, token: u32) -> bool {
        token < COMB && {
            let s = &self.simples[token as usize];
            s.kind == SimpleKind::Parent || s.inner != NONE && self.lists[s.inner as usize].has_parent
        }
    }

    /// Joins the suffix of `&-suffix` to the last simple selector pushed.
    fn apply_suffix(&mut self, v: &mut Values, parent: u32) -> R<()> {
        if v.text(self.simples[parent as usize].text).len() > 1 {
            let last = *self.tokens.last().unwrap();
            *self.tokens.last_mut().unwrap() = self.with_suffix(v, last, parent)?;
        }
        Ok(())
    }

    /// The simple selector `last` with the suffix of `parent`, a `&-suffix`.
    pub fn with_suffix(&mut self, v: &mut Values, last: u32, parent: u32) -> R<u32> {
        let suffix = &self.simple_text(v, parent)[1..];
        let simple = self.simples[last as usize];
        let text = v.text(simple.text);
        if matches!(simple.kind, SimpleKind::Universal | SimpleKind::Attr) || text.ends_with(')') {
            return unsupported("a suffix for a parent selector that cannot take it");
        }
        Ok(self.simple(v, &format!("{text}{suffix}"), simple.kind, NONE))
    }

    // ---- text -----------------------------------------------------------

    pub fn sel_invisible(&self, sel: u32) -> bool {
        self.lists[sel as usize].hidden
    }

    fn write_complex<'a>(&self, v: &Values<'a>, out: &mut Vec<u8>, c: Complex, layout: Layout) {
        let mut start = out.len();
        for (i, &t) in self.tokens_of(c).iter().enumerate() {
            if t < COMB {
                let s = &self.simples[t as usize];
                let text = v.text(s.text);
                let again = s.inner != NONE && (layout == Layout::Short || self.lists[s.inner as usize].rewritten);
                if again && layout != Layout::Whole {
                    // `:not(%a)` matches everything.
                    if !(text.starts_with(":not(") && self.lists[s.inner as usize].hidden) {
                        put(out, &text.as_bytes()[..=text.find('(').unwrap()]);
                        self.write_selector(v, out, s.inner, layout);
                        out.push(b')');
                    } else if out.len() == start && self.tokens_of(c).get(i + 1).is_none_or(|&t| t >= COMB) {
                        out.push(b'*');
                    }
                } else if layout == Layout::Short && s.kind == SimpleKind::Attr {
                    write_short_attribute(out, text);
                } else {
                    put(out, text.as_bytes());
                }
                continue;
            } else if t == DESC {
                out.push(b' ');
            } else if layout == Layout::Short {
                out.push(t as u8);
            } else {
                if i > 0 {
                    out.push(b' ');
                }
                out.push(t as u8);
                out.push(b' ');
            }
            start = out.len();
        }
    }

    /// Writes a selector list.
    pub fn write_selector<'a>(&self, v: &Values<'a>, out: &mut Vec<u8>, sel: u32, layout: Layout) {
        let mut first = true;
        for &c in self.complexes_of(sel) {
            if layout != Layout::Whole && c.hidden {
                continue;
            }
            if !first {
                out.push(b',');
                if layout == Layout::Short {
                } else if c.line_break {
                    out.push(b'\n');
                    indent(out, if let Layout::Printed(depth) = layout { depth } else { 0 });
                } else {
                    out.push(b' ');
                }
            }
            first = false;
            self.write_complex(v, out, c, layout);
        }
    }

    /// The value of `&`: a comma list of space lists of strings.
    pub fn selector_value(&self, v: &mut Values, sel: u32) -> V {
        let complexes: Vec<Complex> = self.complexes_of(sel).to_vec();
        let mut items = Vec::with_capacity(complexes.len());
        for c in complexes {
            let (mut parts, mut compound) = (Vec::new(), String::new());
            for t in self.tokens_of(c).to_vec() {
                if t < COMB {
                    compound.push_str(self.simple_text(v, t));
                    continue;
                }
                parts.push(v.str(false, &compound));
                compound.clear();
                if t != DESC {
                    parts.push(v.str(false, &char::from(t as u8).to_string()));
                }
            }
            parts.push(v.str(false, &compound));
            items.push(v.list(&parts, Sep::Space, false));
        }
        v.list(&items, Sep::Comma, false)
    }
}

/// Writes `[a="b" i]` without the space before the `i`, and characters for
/// private use as they are.
fn write_short_attribute(out: &mut Vec<u8>, text: &str) {
    let start = out.len();
    let (mut rest, mut last) = (text, 0);
    while let Some(at) = rest.find('\\') {
        put(out, &rest.as_bytes()[..at]);
        let digits = rest[at + 1..].bytes().take_while(u8::is_ascii_hexdigit).count();
        let end = at + 1 + digits.max(1);
        match u32::from_str_radix(&rest[at + 1..at + 1 + digits], 16).ok().and_then(char::from_u32) {
            Some(c) if c >= '\u{e000}' => {
                put(out, c.encode_utf8(&mut [0; 4]).as_bytes());
                last = usize::from(rest.as_bytes().get(end) == Some(&b' '));
            }
            _ => put(out, &rest.as_bytes()[at..end]),
        }
        rest = &rest[end + std::mem::take(&mut last)..];
    }
    put(out, rest.as_bytes());
    if let [.., b'"' | b'\'', b' ', b'a'..=b'z' | b'A'..=b'Z', b']'] = out[start..] {
        out.remove(out.len() - 3);
    }
}

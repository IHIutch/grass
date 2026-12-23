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
    /// The same if combinators in wrong places were allowed.
    hidden_anyway: bool,
    /// Has an argument with a combinator in a wrong place.
    pub bogus: bool,
}

/// What is wrong with the combinators of a selector, which CSS only allows
/// between two others.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bogus {
    No,
    /// One stands at the start.
    Leading,
    /// Something that is never printed: one at the end, for example.
    Inside,
    /// Not even a selector nested in this one can be printed.
    Useless,
}

/// How to write a selector.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// All of it, in one line for each part that had its own.
    Whole,
    /// The same as Dart Sass shows it to the program and in messages: without
    /// `:not()` around nothing but hidden selectors.
    Shown,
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
    hidden_anyway: bool,
    pub bogus: Bogus,
}

#[derive(Clone, Copy)]
struct Sel {
    start: u32,
    len: u32,
    has_parent: bool,
    /// Every complex selector is hidden.
    hidden: bool,
    hidden_anyway: bool,
    /// The worst that is wrong with one of them.
    bogus: Bogus,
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
    /// Where the parts of the list being parsed are, if someone asks.
    places: Option<Vec<Spots>>,
    /// The text `&`, once that was parsed.
    bare: u32,
    /// Compound selectors that were read without white space between them: how
    /// to write them, and where they are in the text. Someone has to say so.
    pub adjacent: Vec<(String, (usize, usize))>,
}

/// Where a complex selector is in a text, the first compound with and without
/// the combinators after it, everything from there on, and the last simple
/// selector. Dart Sass says that every compound starts where the first one does.
#[derive(Clone, Copy)]
pub struct Spots {
    pub whole: (usize, usize),
    pub first: (usize, usize),
    pub first_alone: (usize, usize),
    pub compound: (usize, usize),
    pub simple: (usize, usize),
}

/// A complex selector with combinators in wrong places.
pub struct BogusPart {
    pub text: String,
    pub kind: Bogus,
    pub born: Born,
}

/// Where a part of a resolved selector was written.
#[derive(Clone, Copy)]
pub struct Born {
    /// The node of the rule, and the place in its list.
    pub node: u32,
    pub part: u32,
    pub extent: Extent,
}

#[derive(Clone, Copy)]
pub enum Extent {
    Whole,
    /// The first compound with the combinators after it, and without them.
    First,
    FirstAlone,
}

/// Where the end of a part of a resolved selector was written: in a part of the
/// rule itself, or in one of its parent.
#[derive(Clone, Copy)]
pub enum Written {
    Own(usize),
    Parent(usize),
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
            places: None,
            bare: NONE,
            adjacent: Vec::new(),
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
        let (mut hidden, mut hidden_anyway, mut bogus) = (false, false, Bogus::No);
        let tokens = &self.tokens[start..];
        let mut lead = 0;
        for (i, &t) in tokens.iter().enumerate() {
            if t < COMB {
                let s = &self.simples[t as usize];
                hidden |= s.hidden;
                hidden_anyway |= s.hidden_anyway;
                if s.bogus {
                    bogus = Bogus::Useless;
                }
            } else if t != DESC {
                if i == lead {
                    lead += 1;
                    bogus = bogus.max(if lead > 1 { Bogus::Useless } else { Bogus::Leading });
                } else if tokens[i - 1] >= COMB {
                    bogus = Bogus::Useless;
                }
                if i + 1 == tokens.len() {
                    bogus = bogus.max(Bogus::Inside);
                }
            }
        }
        hidden |= bogus >= Bogus::Inside;
        let len = tokens.len() as u32;
        Complex { start: start as u32, len, line_break, hidden, hidden_anyway, bogus }
    }

    /// Whether selectors that differ only in combinators in wrong places are
    /// all hidden, and what is wrong with this one.
    pub fn bogus(&self, sel: u32) -> (bool, Bogus) {
        let s = &self.lists[sel as usize];
        (s.hidden_anyway, s.bogus)
    }

    fn close_list(&mut self, start: usize) -> u32 {
        let mut sel = Sel {
            start: start as u32,
            len: (self.complexes.len() - start) as u32,
            has_parent: false,
            hidden: true,
            hidden_anyway: true,
            bogus: Bogus::No,
            rewritten: false,
        };
        for c in &self.complexes[start..] {
            sel.hidden &= c.hidden;
            sel.hidden_anyway &= c.hidden_anyway;
            sel.bogus = sel.bogus.max(c.bogus);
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

/// What a selector may contain.
#[derive(Clone, Copy)]
pub struct Allow {
    /// `&`.
    pub parents: bool,
    /// Only what plain CSS has. There `&` may stand anywhere.
    pub plain: bool,
}

/// Reads a text that is a selector, or something else with the same tokens.
pub struct P<'s> {
    text: &'s str,
    pub s: &'s [u8],
    pub at: usize,
    allow: Allow,
    /// Where the last compound selector starts, and the last simple one is.
    last: (usize, (usize, usize)),
}

impl<'s> P<'s> {
    pub fn new(text: &'s str, allow: Allow) -> Self {
        P { text, s: text.as_bytes(), at: 0, allow, last: (0, (0, 0)) }
    }
    #[cold]
    pub fn err<T>(&self, message: &str) -> R<T> {
        error_in(self.text, self.at, self.at, message)
    }
    pub fn expect(&mut self, c: u8) -> R<()> {
        if self.peek() != c {
            return self.err(&format!("expected \"{}\".", c as char));
        }
        self.at += 1;
        Ok(())
    }
    pub fn peek(&self) -> u8 {
        self.s.get(self.at).copied().unwrap_or(0)
    }
    /// Skips whitespace and comments; reports whether a newline was among it.
    pub fn space(&mut self) -> bool {
        let mut newline = false;
        loop {
            match self.peek() {
                b'\n' => newline = true,
                b' ' | b'\t' | b'\r' | 0x0c => {}
                b'/' if self.s.get(self.at + 1) == Some(&b'*') => {
                    self.comment();
                    continue;
                }
                b'/' if self.s.get(self.at + 1) == Some(&b'/') => {
                    self.at += self.s[self.at..].iter().take_while(|&&c| !is_newline(c)).count();
                    continue;
                }
                _ => return newline,
            }
            self.at += 1;
        }
    }
    fn comment(&mut self) {
        let end = self.text[self.at + 2..].find("*/");
        self.at = end.map_or(self.s.len(), |end| self.at + end + 4);
    }
    /// Reads the characters of a name, with escapes where it needs them after
    /// `before`. Returns the name if it is not what the text says.
    fn name(&mut self, before: &str) -> R<Option<String>> {
        let start = self.at;
        while is_name(self.peek()) {
            self.at += 1;
        }
        if self.peek() != b'\\' {
            return Ok(None);
        }
        self.at = start;
        let mut name = before.to_owned();
        while is_name(self.peek()) || self.peek() == b'\\' {
            let (c, end) = self.next_letter()?;
            name.push(c);
            self.at = end;
        }
        Ok(identifier(&name).map(|name| name[before.len()..].to_owned()))
    }
    /// Skips combinators and white space, and returns where the last one ends.
    fn combinators(&mut self) -> usize {
        let mut end = self.at;
        loop {
            self.space();
            if !matches!(self.peek(), b'>' | b'+' | b'~') {
                return end;
            }
            self.at += 1;
            end = self.at;
        }
    }
    pub fn starts_ident(&self) -> bool {
        let first = self.peek();
        let second = self.s.get(self.at + 1).copied().unwrap_or(0);
        is_name_start(first)
            || first == b'\\'
            || first == b'-' && (is_name_start(second) || matches!(second, b'-' | b'\\'))
    }
    fn ident(&mut self) -> R<Option<String>> {
        if !self.starts_ident() {
            self.at += usize::from(self.peek() == b'-');
            return self.err("Expected identifier.");
        }
        self.name("")
    }
    /// A name with its escapes in the usual form.
    pub fn ident_text(&mut self) -> R<String> {
        let start = self.at;
        Ok(self.ident()?.unwrap_or_else(|| self.text[start..self.at].to_owned()))
    }
    /// Reads a name after its namespace if there is one: `a`, `*|a` or `|a`.
    fn qualified_name(&mut self) -> R<String> {
        let mut out = String::new();
        if self.peek() == b'*' {
            self.at += 1;
            out.push('*');
            if self.peek() != b'|' {
                return self.err("expected \"|\".");
            }
        } else if self.peek() != b'|' {
            out.push_str(&self.ident_text()?);
            if self.peek() != b'|' || self.s.get(self.at + 1) == Some(&b'=') {
                return Ok(out);
            }
        }
        self.at += 1;
        out.push('|');
        out.push_str(&self.ident_text()?);
        Ok(out)
    }
    /// Reads `letter` in either case.
    fn letter(&mut self, letter: u8) -> R<bool> {
        let (next, end) = self.next_letter()?;
        let found = next.eq_ignore_ascii_case(&(letter as char));
        if found {
            self.at = end;
        }
        Ok(found)
    }
    /// The next character, or the one an escape stands for, and where it ends.
    fn next_letter(&self) -> R<(char, usize)> {
        let found = match self.text[self.at..].chars().next() {
            Some('\\') => escaped(self.text, self.at),
            c => c.map(|c| (c, self.at + c.len_utf8())).or(Some(('\0', self.at + 1))),
        };
        found.map_or_else(|| error_in(self.text, self.at + 1, self.at + 1, "Expected escape sequence."), Ok)
    }
    fn word(&mut self, word: &str) -> R<()> {
        let start = self.at;
        for &letter in word.as_bytes() {
            if !self.letter(letter)? {
                return error_in(self.text, start, start, format!("Expected \"{word}\"."));
            }
        }
        if is_name(self.peek()) || self.peek() == b'\\' {
            return error_in(self.text, start, start, format!("Expected \"{word}\""));
        }
        Ok(())
    }
    /// Reads the word if it is next.
    pub fn scan_word(&mut self, word: &str) -> bool {
        let start = self.at;
        let found = self.starts_ident() && self.word(word).is_ok();
        if !found {
            self.at = start;
        }
        found
    }
    pub fn some_space(&mut self) -> R<()> {
        if !is_space(self.peek()) && !self.text[self.at..].starts_with("/*") {
            return self.err("Expected whitespace.");
        }
        self.space();
        Ok(())
    }
    /// Reads `url(...)` without quotes. White space at its ends goes.
    fn url(&mut self) -> Option<String> {
        let start = self.at;
        if !self.s[start..].get(..4)?.eq_ignore_ascii_case(b"url(") {
            return None;
        }
        self.at += 4;
        self.space();
        let from = self.at;
        loop {
            match self.peek() {
                b'\\' => self.at = escaped(self.text, self.at)?.1,
                b'%' | b'&' | b'#' | b'*'..=b'~' | 0x80.. => self.at += 1,
                _ => break,
            }
        }
        let url = format!("url({})", &self.text[from..self.at]);
        self.space();
        if self.peek() != b')' {
            self.at = start;
            return None;
        }
        self.at += 1;
        Some(url)
    }
    fn digits(&mut self, out: &mut String) -> bool {
        let from = self.at;
        while self.peek().is_ascii_digit() {
            self.at += 1;
        }
        out.push_str(&self.text[from..self.at]);
        self.at > from
    }
    /// `even`, `3`, `-2n + 1` and so on, written without spaces to `out`.
    fn an_plus_b(&mut self, out: &mut String) -> R<()> {
        for word in ["even", "odd"] {
            if self.next_letter()?.0.eq_ignore_ascii_case(&(word.as_bytes()[0] as char)) {
                out.push_str(word);
                return self.word(word);
            }
        }
        self.sign(out);
        if self.digits(out) {
            self.space();
            if !self.letter(b'n')? {
                return Ok(());
            }
        } else if !self.letter(b'n')? {
            return self.err("Expected \"n\".");
        }
        out.push('n');
        self.space();
        if self.sign(out) {
            self.space();
            if !self.digits(out) {
                return self.err("Expected a number.");
            }
        }
        Ok(())
    }
    fn sign(&mut self, out: &mut String) -> bool {
        let found = matches!(self.peek(), b'+' | b'-');
        if found {
            out.push(self.peek() as char);
            self.at += 1;
        }
        found
    }
    /// Reads an argument that has no meaning here, up to its end, as text that
    /// is almost what was written.
    pub fn raw_argument(&mut self, out: &mut String) -> R<()> {
        let mut open = Vec::new();
        let mut newline = false;
        while self.at < self.s.len() {
            let start = self.at;
            let next = self.s.get(start + 1).copied().unwrap_or(0);
            match self.s[start] {
                // Runs of these shrink to the last one.
                b' ' | b'\t' => {
                    if newline || !is_space(next) {
                        out.push(' ');
                    }
                    self.at += 1;
                    continue;
                }
                c if is_newline(c) => {
                    if start == 0 || !is_newline(self.s[start - 1]) {
                        out.push('\n');
                    }
                    self.at += 1;
                    newline = true;
                    continue;
                }
                b'"' | b'\'' => _ = self.string()?,
                b'/' if next == b'*' => self.comment(),
                c @ (b'(' | b'[' | b'{') => {
                    open.push(if c == b'(' { b')' } else { c + 2 });
                    self.at += 1;
                }
                c @ (b')' | b']' | b'}') => match open.pop() {
                    None => return Ok(()),
                    Some(close) if close != c => return self.err(&format!("expected \"{}\".", close as char)),
                    _ => self.at += 1,
                },
                b';' if open.is_empty() => return Ok(()),
                b'u' | b'U' => match self.url() {
                    Some(url) => {
                        out.push_str(&url);
                        newline = false;
                        continue;
                    }
                    None => _ = self.name("")?,
                },
                _ if self.starts_ident() => _ = self.name("")?,
                _ => self.at += 1,
            }
            newline = false;
            out.push_str(&self.text[start..self.at]);
        }
        open.pop().map_or(Ok(()), |close| self.err(&format!("expected \"{}\".", close as char)))
    }
    /// The contents of a quoted string.
    fn string(&mut self) -> R<String> {
        let quote = self.peek();
        self.at += 1;
        let mut value = String::new();
        loop {
            let from = self.at;
            while self.at < self.s.len() && !matches!(self.peek(), b'\\' | b'\n' | b'\r' | 0x0c) && self.peek() != quote
            {
                self.at += 1;
            }
            value.push_str(&self.text[from..self.at]);
            match self.s.get(self.at) {
                Some(&c) if c == quote => {
                    self.at += 1;
                    return Ok(value);
                }
                Some(b'\\') => self.at = unescape_in_string(self.text, self.at, &mut value),
                _ => return self.err(&format!("Expected {}.", quote as char)),
            }
        }
    }
}

/// Where `name` first stands in `text` without being a part of a longer name.
pub fn find_name(text: &str, name: &str) -> usize {
    let whole =
        |&(i, _): &(usize, &str)| !text[i + name.len()..].bytes().next().is_some_and(|c| is_name(c) || c == b'\\');
    text.match_indices(name).find(whole).map_or(0, |found| found.0)
}

/// The namespace of a type or universal selector, if it names one, and the
/// name: `*` for the latter.
pub fn namespace_and_name(text: &str) -> (Option<&str>, &str) {
    let mut escaped = false;
    let bar = text.bytes().position(|c| {
        let bar = c == b'|' && !escaped;
        escaped = c == b'\\' && !escaped;
        bar
    });
    bar.map_or((None, text), |at| (Some(&text[..at]), &text[at + 1..]))
}

/// Pseudo-classes whose argument is a selector list.
fn takes_selector(name: &str) -> bool {
    matches!(
        unvendor(name),
        "not" | "is" | "matches" | "where" | "current" | "any" | "has" | "host" | "host-context" | "slotted"
    )
}

const OF: &str = " of ";

/// What a pseudo selector says before the selectors in its argument: `:is(`,
/// or `:nth-child(2n+1 of `.
pub fn before_selectors(text: &str) -> &str {
    let open = text.find('(').unwrap();
    let nth = matches!(unvendor(text[..open].trim_start_matches(':')), "nth-child" | "nth-last-child");
    let end = if nth { text.find(OF).unwrap() + OF.len() } else { open + 1 };
    &text[..end]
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

    /// What was read since `start`: a name, or `name` if it had escapes, after
    /// `marks` other characters.
    #[inline(always)]
    fn simple_named<'a>(
        &mut self,
        v: &mut Values<'a>,
        p: &P<'a>,
        start: usize,
        marks: usize,
        name: Option<String>,
        kind: SimpleKind,
    ) -> u32 {
        match name {
            None => self.simple_static(v, &p.text[start..p.at], kind),
            Some(name) => self.simple(v, &format!("{}{name}", &p.text[start..start + marks]), kind, NONE),
        }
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
        let list = self.lists[inner as usize];
        let simple = &mut self.simples[id as usize];
        simple.bogus = list.bogus > if text.starts_with(":has(") { Bogus::Leading } else { Bogus::No };
        (simple.hidden, simple.hidden_anyway) =
            if text.starts_with(":not(") { (simple.bogus, false) } else { (list.hidden, list.hidden_anyway) };
        let plain = |&t: &u32| t >= COMB || self.simples[t as usize].same == t;
        let complexes = self.complexes_of(inner);
        // The first one never starts a line.
        let breaks = complexes.iter().skip(1).any(|c| c.line_break);
        if !breaks && complexes.iter().all(|&c| self.tokens_of(c).iter().all(plain)) {
            return;
        }
        let complexes: Vec<(Vec<u32>, bool)> = complexes
            .iter()
            .map(|&c| {
                let same = |&t: &u32| if t < COMB { self.simples[t as usize].same } else { t };
                (self.tokens_of(c).iter().map(same).collect(), false)
            })
            .collect();
        let inner = self.build(&complexes);
        self.simples[id as usize].same = self.simple_with(v, id, inner);
    }

    /// The simple selector `s` with another argument.
    pub fn simple_with(&mut self, v: &mut Values, s: u32, inner: u32) -> u32 {
        let simple = self.simples[s as usize];
        let old = v.text(simple.text);
        let mut text = before_selectors(old).as_bytes().to_vec();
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
        let hidden = kind == SimpleKind::Placeholder;
        self.simples.push(Simple { text, kind, inner, same: id, hidden, hidden_anyway: hidden, bogus: false });
        self.by_text.set(text, id);
        id
    }

    pub fn simple_text<'a>(&self, v: &Values<'a>, simple: u32) -> &'a str {
        v.text(self.simples[simple as usize].text)
    }

    /// Parses selector text. Equal text parses once per compile, unless it is
    /// plain CSS.
    pub fn parse_with(&mut self, v: &mut Values, text: u32, allow: Allow) -> R<u32> {
        let known = self.parsed.get(text);
        if known != NONE && !allow.plain && (allow.parents || !self.lists[known as usize].has_parent) {
            return Ok(known);
        }
        let s = v.text(text);
        let b = s.as_bytes();
        let said = self.adjacent.len();
        // One plain class, the commonest interpolated selector.
        let sel = if b.len() > 1 && b[0] == b'.' && is_name_start(b[1]) && b[2..].iter().all(|&c| is_name(c)) {
            let id = self.simple_id(text, SimpleKind::Class, NONE);
            let start = self.tokens.len() as u32;
            self.tokens.push(id);
            let (hidden, hidden_anyway, bogus) = (false, false, Bogus::No);
            self.complexes.push(Complex { start, len: 1, line_break: false, hidden, hidden_anyway, bogus });
            self.lists.push(Sel {
                start: self.complexes.len() as u32 - 1,
                len: 1,
                has_parent: false,
                hidden,
                hidden_anyway,
                bogus,
                rewritten: false,
            });
            self.lists.len() as u32 - 1
        } else {
            let mut p = P::new(s, allow);
            let sel = self.selector_list(v, &mut p)?;
            if p.at < b.len() {
                return p.err("expected selector.");
            }
            sel
        };
        if !allow.plain && self.adjacent.len() == said {
            self.parsed.set(text, sel);
        }
        Ok(sel)
    }

    /// The simple selectors of a text that is a compound selector without `&`.
    pub fn parse_compound(&mut self, v: &mut Values, text: u32) -> R<Vec<u32>> {
        let mut p = P::new(v.text(text), Allow { parents: false, plain: false });
        let mut tokens = Vec::new();
        self.compound_selector(v, &mut p, &mut tokens)?;
        if p.at < p.s.len() {
            return p.err("expected selector.");
        }
        Ok(tokens)
    }

    /// Where each complex selector is in a text that was parsed before.
    #[cold]
    pub fn places(&mut self, v: &mut Values, text: u32, plain: bool) -> R<Vec<Spots>> {
        self.places = Some(Vec::new());
        let mut p = P::new(v.text(text), Allow { parents: true, plain });
        let said = self.adjacent.len();
        let done = self.selector_list(v, &mut p);
        self.adjacent.truncate(said);
        let mut places = self.places.take().unwrap_or_default();
        done?;
        for spots in &mut places {
            p.at = spots.whole.0;
            p.combinators();
            let start = p.at.min(spots.whole.1);
            if start < spots.whole.1 {
                self.compound_selector(v, &mut p, &mut Vec::new())?;
            }
            spots.compound.0 = start;
            spots.first_alone = (start, p.at);
            spots.first = (start, p.combinators());
        }
        Ok(places)
    }

    fn selector_list<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>) -> R<u32> {
        let mut line = p.at;
        p.space();
        // Lists in arguments do not count.
        let mut places = self.places.take();
        let mut place = |p: &P, start: usize| {
            if let Some(places) = &mut places {
                let end = start + p.text[start..p.at].trim_end().len();
                places.push(Spots {
                    whole: (start, end),
                    first: (0, 0),
                    first_alone: (0, 0),
                    compound: (0, end),
                    simple: p.last.1,
                });
            }
        };
        let start = p.at;
        let first = self.complex_selector(v, p, false)?;
        place(p, start);
        if p.peek() != b',' {
            self.places = places;
            let start = self.complexes.len();
            self.complexes.push(first);
            return Ok(self.close_list(start));
        }
        let mut done = vec![first];
        while p.peek() == b',' {
            p.at += 1;
            p.space();
            if p.peek() == b',' {
                continue;
            }
            if p.at == p.s.len() {
                break;
            }
            // On another line than the selector before it.
            let line_break = p.s[line..p.at].contains(&b'\n');
            if line_break {
                line = p.at;
            }
            let start = p.at;
            let c = self.complex_selector(v, p, line_break)?;
            place(p, start);
            done.push(c);
        }
        self.places = places;
        let start = self.complexes.len();
        self.complexes.extend(done);
        Ok(self.close_list(start))
    }

    /// Also skips the white space after it.
    fn complex_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>, line_break: bool) -> R<Complex> {
        // Nested selectors in pseudo arguments push tokens too, so collect
        // here and store at the end.
        let mut tokens = self.pool.pop().unwrap_or_default();
        loop {
            let (end, last) = (p.at, p.last.0);
            p.space();
            match p.peek() {
                c @ (b'>' | b'+' | b'~') => {
                    tokens.push(COMB | u32::from(c));
                    p.at += 1;
                    continue;
                }
                b'[' | b'.' | b'#' | b'%' | b':' | b'&' | b'*' | b'|' => {}
                _ if p.starts_ident() => {}
                _ => break,
            }
            let follows = tokens.last().is_some_and(|&t| t < COMB);
            if follows {
                tokens.push(DESC);
            }
            let start = p.at;
            self.compound_selector(v, p, &mut tokens)?;
            if follows && start == end && v.tell {
                self.touches(v, &tokens, (last, p.at));
            }
        }
        if tokens.last().is_none_or(|&t| p.allow.plain && t >= COMB) {
            return p.err("expected selector.");
        }
        let start = self.tokens.len();
        put_ids(&mut self.tokens, &tokens);
        tokens.clear();
        self.pool.push(tokens);
        Ok(self.close_complex(start, line_break))
    }

    /// Notes that no white space is between the last two compound selectors.
    #[cold]
    fn touches(&mut self, v: &Values, tokens: &[u32], place: (usize, usize)) {
        let before = tokens.iter().rposition(|&t| t == DESC).unwrap();
        let start = tokens[..before].iter().rposition(|&t| t >= COMB).map_or(0, |at| at + 1);
        let two = self.build(&[(tokens[start..].to_vec(), false)]);
        let mut text = Vec::new();
        self.write_selector(v, &mut text, two, Layout::Shown);
        self.adjacent.push((String::from_utf8(text).unwrap(), place));
    }

    fn compound_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>, tokens: &mut Vec<u32>) -> R<()> {
        let first = p.at;
        loop {
            let start = p.at;
            let c = p.peek();
            let id = match c {
                b'.' | b'%' | b'#' => {
                    p.at += 1;
                    let name = p.ident()?;
                    if c == b'%' && p.allow.plain {
                        return error_in(p.text, start, p.at, "Placeholder selectors aren't allowed in plain CSS.");
                    }
                    let kind = match c {
                        b'.' => SimpleKind::Class,
                        b'%' => SimpleKind::Placeholder,
                        _ => SimpleKind::Id,
                    };
                    self.simple_named(v, p, start, 1, name, kind)
                }
                b'&' => {
                    if start != first && !p.allow.plain {
                        return p.err("\"&\" may only used at the beginning of a compound selector.");
                    }
                    p.at += 1;
                    let suffix = p.name("a")?;
                    if p.allow.plain && p.at > start + 1 {
                        return error_in(p.text, start, p.at, "Parent selectors can't have suffixes in plain CSS.");
                    }
                    if !p.allow.parents {
                        return error_in(p.text, start, p.at, "Parent selectors aren't allowed here.");
                    }
                    if p.at == start + 1 {
                        self.bare = v.intern_static("&");
                    }
                    self.simple_named(v, p, start, 1, suffix, SimpleKind::Parent)
                }
                b'[' => self.attribute_selector(v, p)?,
                b':' => self.pseudo_selector(v, p)?,
                _ if start == first || c == b'*' => {
                    let any = c == b'*';
                    p.at += usize::from(any);
                    let name = if any || c == b'|' { None } else { p.ident()? };
                    if p.peek() != b'|' {
                        let kind = if any { SimpleKind::Universal } else { SimpleKind::Type };
                        self.simple_named(v, p, start, 0, name, kind)
                    } else if p.s.get(p.at + 1) == Some(&b'*') {
                        let text = format!("{}|*", name.as_deref().unwrap_or(&p.text[start..p.at]));
                        p.at += 2;
                        self.simple(v, &text, SimpleKind::Universal, NONE)
                    } else {
                        p.at = start;
                        let text = p.qualified_name()?;
                        self.simple(v, &text, SimpleKind::Type, NONE)
                    }
                }
                _ => break,
            };
            tokens.push(id);
            p.last = (first, (start, p.at));
        }
        Ok(())
    }

    fn attribute_selector<'a>(&mut self, v: &mut Values<'a>, p: &mut P<'a>) -> R<u32> {
        p.at += 1;
        p.space();
        let mut out = b"[".to_vec();
        out.extend_from_slice(p.qualified_name()?.as_bytes());
        p.space();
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
            let value = if quote == b'"' || quote == b'\'' {
                p.string()?
            } else {
                let start = p.at;
                p.ident()?;
                resolved(&p.text[start..p.at]).expect("it is a name")
            };
            if identifier(&value).as_ref() == Some(&value) && !value.starts_with("--") {
                put(&mut out, value.as_bytes());
            } else {
                write_quoted(&mut out, &value, Form::Css);
            }
            p.space();
            if p.peek().is_ascii_alphabetic() {
                out.push(b' ');
                out.push(p.peek());
                p.at += 1;
                p.space();
            }
        }
        p.expect(b']')?;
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
        let from = p.at;
        let decoded = p.ident()?;
        let name = decoded.as_deref().unwrap_or(&p.text[from..p.at]);
        let kind = if element || matches!(name, "before" | "after" | "first-line" | "first-letter") {
            SimpleKind::PseudoElement
        } else {
            SimpleKind::PseudoClass
        };
        if p.peek() != b'(' {
            return Ok(self.simple_named(v, p, start, from - start, decoded, kind));
        }
        let mut text = format!("{}{name}(", &p.text[start..from]);
        p.at += 1;
        p.space();
        let mut inner = NONE;
        if takes_selector(name) {
            inner = self.selector_list(v, p)?;
            let mut buf = Vec::new();
            self.write_selector(v, &mut buf, inner, Layout::Whole);
            text.push_str(std::str::from_utf8(&buf).unwrap());
        } else if matches!(unvendor(name), "nth-child" | "nth-last-child") {
            p.an_plus_b(&mut text)?;
            p.space();
            if is_space(p.s[p.at - 1]) && p.peek() != b')' {
                p.word("of")?;
                p.space();
                text.push_str(OF);
                inner = self.selector_list(v, p)?;
                let mut buf = Vec::new();
                self.write_selector(v, &mut buf, inner, Layout::Whole);
                text.push_str(std::str::from_utf8(&buf).unwrap());
            }
        } else {
            p.raw_argument(&mut text)?;
            if !element {
                text.truncate(text.trim_end().len());
            }
        }
        p.space();
        p.expect(b')')?;
        text.push(')');
        Ok(self.simple(v, &text, kind, inner))
    }

    // ---- parents --------------------------------------------------------

    /// Replaces `&` with `parent`, or nests below it if there is no `&`.
    /// A selector with `&` takes only its parent's line breaks.
    pub fn resolve_selector<'a>(&mut self, v: &mut Values<'a>, sel: u32, parent: u32, implicit: bool) -> R<u32> {
        self.resolve(v, sel, parent, implicit)
    }

    fn resolve<'a>(&mut self, v: &mut Values<'a>, sel: u32, parent: u32, implicit: bool) -> R<u32> {
        let info = self.lists[sel as usize];
        if parent == NONE {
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
                    if self.tokens[from] < COMB && self.tokens[self.tokens.len() - 1] < COMB {
                        self.tokens.push(DESC);
                    }
                    put_own(&mut self.tokens, from..to);
                    if c.bogus.max(p.bogus) != Bogus::No {
                        done.push(self.close_complex(start, c.line_break || p.line_break));
                        continue;
                    }
                    done.push(Complex {
                        start: start as u32,
                        len: (self.tokens.len() - start) as u32,
                        line_break: c.line_break || p.line_break,
                        hidden: c.hidden || p.hidden,
                        hidden_anyway: c.hidden || p.hidden,
                        bogus: Bogus::No,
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
                    let this = ((j - parents.start) as usize, p);
                    let start = self.tokens.len();
                    put_own(&mut self.tokens, p.start as usize..(p.start + p.len) as usize);
                    self.apply_suffix(v, first, this)?;
                    let mut rest = from + 1..to;
                    let next = self.tokens.get(from + 1).copied().filter(|_| to > from + 1);
                    if self.after_combinator(v, next, first, this)? {
                        rest.start += 1;
                    }
                    put_own(&mut self.tokens, rest);
                    done.push(self.close_complex(start, p.line_break));
                }
                counts.push(done.len());
                continue;
            }
            // General case: every `&` multiplies the results.
            let all = self.tokens[from..to].to_vec();
            let mut results: Vec<(Vec<u32>, bool)> = vec![(Vec::new(), false)];
            for (i, &t) in all.iter().enumerate() {
                if t == DESC {
                    // A parent may have ended with another one.
                    results.iter_mut().filter(|r| *r.0.last().unwrap() < COMB).for_each(|r| r.0.push(t));
                } else if !self.has_parent(t) {
                    results.iter_mut().for_each(|r| r.0.push(t));
                } else if self.simples[t as usize].kind == SimpleKind::Parent {
                    let mut next = Vec::with_capacity(results.len() * parents.len as usize);
                    let next_token = all.get(i + 1).copied();
                    for (tokens, line_break) in &results {
                        for j in parents.start..parents.start + parents.len {
                            let p = self.complexes[j as usize];
                            let this = ((j - parents.start) as usize, p);
                            let start = self.tokens.len();
                            self.tokens.extend_from_slice(tokens);
                            if self.tokens[p.start as usize] >= COMB && tokens.last() == Some(&DESC) {
                                self.tokens.pop();
                            }
                            put_own(&mut self.tokens, p.start as usize..(p.start + p.len) as usize);
                            self.apply_suffix(v, t, this)?;
                            self.after_combinator(v, next_token, t, this)?;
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

    /// The parts of a list that have combinators in wrong places. `born` says
    /// where each was written.
    pub fn bogus_parts(&self, v: &Values, sel: u32, born: &[Born]) -> Vec<BogusPart> {
        let parts = self.complexes_of(sel).iter().zip(born);
        parts
            .filter(|(c, _)| c.bogus != Bogus::No)
            .map(|(&c, &born)| {
                let mut text = Vec::new();
                self.write_complex(v, &mut text, c, Layout::Shown);
                BogusPart { text: String::from_utf8(text).unwrap(), kind: c.bogus, born }
            })
            .collect()
    }

    /// Says for each part of what `resolve` makes of `sel` where its last
    /// compound was written.
    pub fn written_parts(&self, sel: u32, parents: usize, implicit: bool) -> Vec<Written> {
        let mut all: Vec<Vec<Written>> = Vec::new();
        for (i, &c) in self.complexes_of(sel).iter().enumerate() {
            let mut compounds = self.tokens_of(c).split(|&t| t >= COMB).filter(|c| !c.is_empty());
            let has_parent = self.tokens_of(c).iter().any(|&t| self.has_parent(t));
            let several = compounds.clone().filter(|c| self.simples[c[0] as usize].kind == SimpleKind::Parent).count();
            let results = if has_parent {
                parents.pow(several as u32)
            } else if implicit {
                parents
            } else {
                1
            };
            let bare = compounds.next_back().is_some_and(|c| c.len() == 1 && self.is_bare(c[0]));
            all.push((0..results).map(|r| if bare { Written::Parent(r % parents) } else { Written::Own(i) }).collect());
        }
        let most = all.iter().map(Vec::len).max().unwrap_or(0);
        (0..most).flat_map(|round| all.iter().filter_map(move |a| a.get(round))).copied().collect()
    }

    /// The simple selector `&`.
    pub fn bare(&mut self, v: &mut Values) -> u32 {
        self.bare = v.intern_static("&");
        self.simple_id(self.bare, SimpleKind::Parent, NONE)
    }

    /// `&` without a suffix.
    fn is_bare(&self, simple: u32) -> bool {
        let s = &self.simples[simple as usize];
        s.kind == SimpleKind::Parent && self.bare == s.text
    }

    /// Whether a list has `&` anywhere.
    pub fn list_has_parent(&self, sel: u32) -> bool {
        self.lists[sel as usize].has_parent
    }

    pub fn has_parent(&self, token: u32) -> bool {
        token < COMB && {
            let s = &self.simples[token as usize];
            s.kind == SimpleKind::Parent || s.inner != NONE && self.lists[s.inner as usize].has_parent
        }
    }

    /// Whether the parent `p` just pushed for `child`, a `&`, ends with a
    /// combinator, so that the space after `&` goes. Nothing but another
    /// combinator may come `next`.
    #[inline(always)]
    fn after_combinator(&self, v: &Values, next: Option<u32>, child: u32, p: (usize, Complex)) -> R<bool> {
        if self.tokens[self.tokens.len() - 1] < COMB {
            return Ok(false);
        }
        if next.is_some_and(|t| t < COMB) {
            return self.no_parent(v, child, p);
        }
        Ok(next == Some(DESC))
    }

    /// Fails because the parent `p` ends with a combinator.
    #[cold]
    fn no_parent<T>(&self, v: &Values, child: u32, (parent, p): (usize, Complex)) -> R<T> {
        let mut text = Vec::new();
        self.write_complex(v, &mut text, p, Layout::Shown);
        let text = String::from_utf8(text).unwrap();
        error(format!("Selector \"{text}\" can't be used as a parent in a compound selector.")).map_err(|e| {
            Box::new(Error {
                misfit: Some(Misfit { rule: NONE, parent, simple: false, child: self.simple_at(child).text }),
                ..*e
            })
        })
    }

    /// Joins the suffix of `child`, a `&-suffix`, to the last simple selector of
    /// the parent `p` that was just pushed.
    #[inline(always)]
    fn apply_suffix(&mut self, v: &mut Values, child: u32, p: (usize, Complex)) -> R<()> {
        if v.text(self.simples[child as usize].text).len() > 1 {
            let last = *self.tokens.last().unwrap();
            if last >= COMB {
                return self.no_parent(v, child, p);
            }
            *self.tokens.last_mut().unwrap() = self.with_suffix(v, last, child, p.0)?;
        }
        Ok(())
    }

    /// The simple selector `last` with the suffix of `child`, a `&-suffix`. It
    /// is the end of the parent with that number.
    pub fn with_suffix(&mut self, v: &mut Values, last: u32, child: u32, parent: usize) -> R<u32> {
        let suffix = &self.simple_text(v, child)[1..];
        let simple = self.simples[last as usize];
        let text = v.text(simple.text);
        if matches!(simple.kind, SimpleKind::Universal | SimpleKind::Attr | SimpleKind::Parent) || text.ends_with(')') {
            return error(format!("Selector \"{text}\" can't have a suffix")).map_err(|e| {
                Box::new(Error {
                    misfit: Some(Misfit { rule: NONE, parent, simple: true, child: self.simple_at(child).text }),
                    ..*e
                })
            });
        }
        Ok(self.simple(v, &format!("{text}{suffix}"), simple.kind, NONE))
    }

    // ---- text -----------------------------------------------------------

    pub fn sel_invisible(&self, sel: u32) -> bool {
        self.lists[sel as usize].hidden
    }

    pub fn write_complex<'a>(&self, v: &Values<'a>, out: &mut Vec<u8>, c: Complex, layout: Layout) {
        let mut start = out.len();
        let mut spaced = true;
        for (i, &t) in self.tokens_of(c).iter().enumerate() {
            if t < COMB {
                let s = &self.simples[t as usize];
                let text = v.text(s.text);
                let again = s.inner != NONE && (layout == Layout::Short || self.lists[s.inner as usize].rewritten);
                if again && layout != Layout::Whole {
                    // `:not(%a)` matches everything.
                    if !(text.starts_with(":not(") && self.lists[s.inner as usize].hidden) {
                        put(out, before_selectors(text).as_bytes());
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
                spaced = false;
                continue;
            } else if t == DESC {
                out.push(b' ');
            } else if layout == Layout::Short {
                out.push(t as u8);
            } else {
                if !spaced {
                    out.push(b' ');
                }
                out.push(t as u8);
                spaced = i + 1 < c.len as usize;
                if spaced {
                    out.push(b' ');
                }
            }
            start = out.len();
        }
    }

    /// Writes a selector list.
    pub fn write_selector<'a>(&self, v: &Values<'a>, out: &mut Vec<u8>, sel: u32, layout: Layout) {
        let mut first = true;
        for &c in self.complexes_of(sel) {
            if matches!(layout, Layout::Printed(_) | Layout::Short) && c.hidden {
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
            let mut parts = Vec::new();
            let tokens = self.tokens_of(c).to_vec();
            let (mut from, mut at) = (c.start, c.start);
            for t in tokens.into_iter().chain([DESC]) {
                at += 1;
                if t < COMB {
                    continue;
                }
                if at - 1 > from {
                    let mut text = Vec::new();
                    self.write_complex(v, &mut text, Complex { start: from, len: at - 1 - from, ..c }, Layout::Shown);
                    parts.push(v.str(false, std::str::from_utf8(&text).unwrap()));
                }
                from = at;
                if t != DESC {
                    parts.push(v.str(false, &char::from(t as u8).to_string()));
                }
            }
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

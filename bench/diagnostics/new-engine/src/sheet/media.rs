//! Media queries: parsing evaluated text and merging nested queries.

use super::sel::{Allow, P};
use crate::values::*;

#[derive(Clone, PartialEq, Eq)]
struct Query {
    modifier: String,
    kind: String,
    conditions: Vec<String>,
    /// Joined with `and` rather than `or`.
    all: bool,
    /// The query as printed.
    text: u32,
}

#[derive(Default)]
pub struct MediaTable {
    lists: Vec<Vec<Query>>,
    /// Each list as printed.
    texts: Vec<u32>,
    /// Text id to index in `lists`.
    by_text: Vec<(u32, u32)>,
    /// Text ids of the queries each nested `@media` was merged from.
    sources: Vec<Vec<u32>>,
}

/// The media queries that apply at some point of the stylesheet.
#[derive(Clone, Copy)]
pub struct Media {
    /// Index in `MediaTable::lists`.
    pub list: u32,
    /// Index in `MediaTable::sources`, or NONE if nothing was merged.
    sources: u32,
    /// The block of the `@media` that these are from: the outermost if they
    /// were merged.
    pub block: Span,
}

enum Merged {
    Empty,
    Impossible,
    Query(Query),
}

impl Query {
    fn print(&self) -> String {
        let mut s = String::new();
        if !self.modifier.is_empty() {
            s.push_str(&self.modifier);
            s.push(' ');
        }
        s.push_str(&self.kind);
        if !self.kind.is_empty() && !self.conditions.is_empty() {
            s.push_str(" and ");
        }
        s + &self.joined([" and ", " or "])
    }

    /// The conditions with one of these between them.
    fn joined(&self, words: [&str; 2]) -> String {
        match &self.conditions[..] {
            [only] if self.negated() => format!("not {}", &only["(not ".len()..only.len() - 1]),
            all => all.join(words[usize::from(!self.all)]),
        }
    }

    /// The parentheses around a condition with `not` are left out.
    fn negated(&self) -> bool {
        self.conditions.first().is_some_and(|c| c.starts_with("(not "))
    }

    fn all_types(&self) -> bool {
        self.kind.is_empty() || self.kind.eq_ignore_ascii_case("all")
    }

    /// The intersection of two queries.
    fn merge(&self, other: &Query) -> Merged {
        if !self.all || !other.all {
            return Merged::Impossible;
        }
        let make = |from: &Query, kind: &str, conditions: Vec<String>| {
            Merged::Query(Query {
                modifier: from.modifier.clone(),
                kind: kind.to_owned(),
                conditions,
                all: true,
                text: 0,
            })
        };
        let both = || self.conditions.iter().chain(&other.conditions).cloned().collect::<Vec<_>>();
        let not = |q: &Query| q.modifier.eq_ignore_ascii_case("not");
        let same_kind = self.kind.eq_ignore_ascii_case(&other.kind);
        if self.kind.is_empty() && other.kind.is_empty() {
            return make(self, "", both());
        }
        if not(self) != not(other) {
            let (negative, positive) = if not(self) { (self, other) } else { (other, self) };
            if same_kind {
                let subset = negative.conditions.iter().all(|c| positive.conditions.contains(c));
                return if subset { Merged::Empty } else { Merged::Impossible };
            }
            if self.all_types() || other.all_types() {
                return Merged::Impossible;
            }
            return make(positive, &positive.kind, positive.conditions.clone());
        }
        if not(self) {
            if !same_kind {
                return Merged::Impossible;
            }
            let (more, fewer) =
                if self.conditions.len() > other.conditions.len() { (self, other) } else { (other, self) };
            if fewer.conditions.iter().all(|c| more.conditions.contains(c)) {
                return make(self, &self.kind, more.conditions.clone());
            }
            return Merged::Impossible;
        }
        if self.all_types() {
            let kind = if other.all_types() && self.kind.is_empty() { "" } else { &other.kind };
            return make(other, kind, both());
        }
        if other.all_types() {
            return make(self, &self.kind, both());
        }
        if !same_kind {
            return Merged::Empty;
        }
        make(if self.modifier.is_empty() { other } else { self }, &self.kind, both())
    }
}

fn parse_query(p: &mut P) -> R<Query> {
    let mut q = Query { modifier: String::new(), kind: String::new(), conditions: Vec::new(), all: true, text: 0 };
    if p.peek() == b'(' {
        q.conditions.push(in_parens(p)?);
        p.space();
        q.all = !p.scan_word("or");
        if !q.all || p.scan_word("and") {
            more_conditions(p, if q.all { "and" } else { "or" }, &mut q.conditions)?;
        }
        return Ok(q);
    }
    q.kind = p.ident_text()?;
    if q.kind.eq_ignore_ascii_case("not") {
        p.some_space()?;
        if !p.starts_ident() {
            q.kind.clear();
            q.conditions.push(format!("(not {})", in_parens(p)?));
            return Ok(q);
        }
    }
    p.space();
    if !p.starts_ident() {
        return Ok(q);
    }
    if !p.scan_word("and") {
        q.modifier = std::mem::replace(&mut q.kind, p.ident_text()?);
        p.space();
        if !p.scan_word("and") {
            return Ok(q);
        }
    }
    p.some_space()?;
    if p.scan_word("not") {
        p.some_space()?;
        q.conditions.push(format!("(not {})", in_parens(p)?));
    } else {
        q.conditions.push(in_parens(p)?);
        p.space();
        if p.scan_word("and") {
            more_conditions(p, "and", &mut q.conditions)?;
        }
    }
    Ok(q)
}

/// Reads conditions with `word` between them, after the first `word`.
fn more_conditions(p: &mut P, word: &str, conditions: &mut Vec<String>) -> R<()> {
    loop {
        p.some_space()?;
        conditions.push(in_parens(p)?);
        p.space();
        if !p.scan_word(word) {
            return Ok(());
        }
    }
}

fn in_parens(p: &mut P) -> R<String> {
    if p.peek() != b'(' {
        return p.err("expected media condition in parentheses.");
    }
    p.at += 1;
    let mut text = "(".to_owned();
    p.raw_argument(&mut text)?;
    if text.len() == 1 {
        return p.err("Expected token.");
    }
    if p.peek() != b')' {
        return p.err("expected \")\".");
    }
    p.at += 1;
    Ok(text + ")")
}

impl MediaTable {
    /// What applies in `@media` with this query text inside `outer`. None if
    /// nothing can match.
    pub fn nested<'a>(&mut self, v: &mut Values<'a>, text: u32, outer: Option<Media>, block: Span) -> R<Option<Media>> {
        let list = self.parse_media(v, text)?;
        let alone = Media { list, sources: NONE, block };
        let Some(outer) = outer else { return Ok(Some(alone)) };
        let before = self.sources.get(outer.sources as usize).cloned().unwrap_or_default();
        Ok(match self.merge_media(v, outer.list, list, before) {
            None => Some(alone),
            Some((NONE, _)) => None,
            Some((list, sources)) => {
                self.sources.push(sources);
                Some(Media { list, sources: self.sources.len() as u32 - 1, block: outer.block })
            }
        })
    }

    /// The list as printed.
    pub fn text(&self, list: u32) -> u32 {
        self.texts[list as usize]
    }

    /// Writes a list as compressed CSS, from the space after `@media` on.
    pub fn write_short(&self, out: &mut Vec<u8>, list: u32) {
        for (i, q) in self.lists[list as usize].iter().enumerate() {
            if i > 0 {
                out.push(b',');
            } else if !q.kind.is_empty() || q.conditions.len() == 1 && q.negated() {
                out.push(b' ');
            }
            for part in [q.modifier.as_str(), if q.modifier.is_empty() { "" } else { " " }, &q.kind] {
                put(out, part.as_bytes());
            }
            if !q.kind.is_empty() && !q.conditions.is_empty() {
                put(out, b" and ");
            }
            put(out, q.joined(["and ", "or "]).as_bytes());
        }
    }

    /// Whether every query of `list` is among those `media` was merged from.
    pub fn merged_from(&self, media: Media, list: u32) -> bool {
        self.sources
            .get(media.sources as usize)
            .is_some_and(|sources| self.lists[list as usize].iter().all(|q| sources.contains(&q.text)))
    }

    /// Whether the lists of `outer` and one inside it can be merged.
    pub fn merges(&mut self, v: &mut Values, outer: Media, list: u32) -> bool {
        self.merge_media(v, outer.list, list, Vec::new()).is_some()
    }

    /// Parses evaluated query text; returns an index into `lists`.
    fn parse_media<'a>(&mut self, v: &mut Values<'a>, text: u32) -> R<u32> {
        if let Some(&(_, id)) = self.by_text.iter().find(|m| m.0 == text) {
            return Ok(id);
        }
        let p = &mut P::new(v.text(text), Allow { parents: false, plain: false });
        let mut queries = Vec::new();
        loop {
            p.space();
            let mut q = parse_query(p)?;
            q.text = v.intern(&q.print());
            queries.push(q);
            p.space();
            if p.peek() != b',' {
                break;
            }
            p.at += 1;
        }
        if p.at < p.s.len() {
            return p.err("expected no more input.");
        }
        let id = self.add_media(v, queries);
        self.by_text.push((text, id));
        Ok(id)
    }

    /// Merges the queries of a nested rule into those around it. Returns the
    /// new list, or NONE if nothing can match, and every query it came from.
    /// `None` when CSS cannot express the result.
    fn merge_media<'a>(&mut self, v: &mut Values<'a>, outer: u32, inner: u32, mut sources: Vec<u32>) -> Option<(u32, Vec<u32>)> {
        let mut out = Vec::new();
        for a in &self.lists[outer as usize] {
            for b in &self.lists[inner as usize] {
                match a.merge(b) {
                    Merged::Empty => {}
                    Merged::Impossible => return None,
                    Merged::Query(q) => out.push(q),
                }
            }
        }
        if out.is_empty() {
            return Some((NONE, sources));
        }
        for q in &mut out {
            q.text = v.intern(&q.print());
        }
        for list in [outer, inner] {
            sources.extend(self.lists[list as usize].iter().map(|q| q.text));
        }
        Some((self.add_media(v, out), sources))
    }

    fn add_media<'a>(&mut self, v: &mut Values<'a>, queries: Vec<Query>) -> u32 {
        let text = queries.iter().map(|q| v.text(q.text)).collect::<Vec<_>>().join(", ");
        let text = v.intern(&text);
        self.lists.push(queries);
        self.texts.push(text);
        self.lists.len() as u32 - 1
    }
}

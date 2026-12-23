//! Media queries: parsing evaluated text and merging nested queries.

use std::borrow::Cow;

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
        s + &self.conditions.join(if self.all { " and " } else { " or " })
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
            } else if !q.kind.is_empty() {
                out.push(b' ');
            }
            for part in [q.modifier.as_str(), if q.modifier.is_empty() { "" } else { " " }, &q.kind] {
                put(out, part.as_bytes());
            }
            if !q.kind.is_empty() && !q.conditions.is_empty() {
                put(out, b" and ");
            }
            put(out, q.conditions.join(if q.all { "and " } else { "or " }).as_bytes());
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
        let s = v.text(text);
        let mut queries = Vec::new();
        let (mut depth, mut from) = (0, 0);
        let mut escaped = false;
        for (i, b) in s.bytes().chain([b',']).enumerate() {
            let was = escaped;
            escaped = b == b'\\' && !was;
            if was && i < s.len() {
                continue;
            }
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b',' if depth == 0 => {
                    let q = self.parse_query(v, s[from..i].trim())?;
                    queries.push(q);
                    from = i + 1;
                }
                _ => {}
            }
        }
        let id = self.add_media(v, queries);
        self.by_text.push((text, id));
        Ok(id)
    }

    fn parse_query<'a>(&mut self, v: &mut Values<'a>, s: &str) -> R<Query> {
        // Split into words and parenthesised conditions.
        let mut words: Vec<Cow<str>> = Vec::new();
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if is_space(b[i]) {
                i += 1;
                continue;
            }
            let start = i;
            if b[i] == b'(' {
                let mut depth = 0;
                loop {
                    match b.get(i) {
                        Some(b'(') => depth += 1,
                        Some(b')') => depth -= 1,
                        Some(b'\\') => i += 1,
                        None => return unsupported("a media query that interpolation makes invalid"),
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            } else if is_name_start(b[i]) || matches!(b[i], b'\\' | b'-') {
                if b[i] == b'-' && !b.get(i + 1).is_some_and(|&c| is_name_start(c) || matches!(c, b'\\' | b'-')) {
                    return unsupported("a media query that interpolation makes invalid");
                }
                let mut word = String::new();
                while i < b.len() && (is_name(b[i]) || b[i] == b'\\') {
                    if b[i] == b'\\' {
                        let first = matches!(&word[..], "" | "-");
                        let end = unescape(s, i, first, &mut word);
                        i = match end {
                            Some(end) => end,
                            None => return unsupported("a media query that interpolation makes invalid"),
                        };
                        continue;
                    }
                    let from = i;
                    i += b[i..].iter().take_while(|&&c| is_name(c)).count();
                    word.push_str(&s[from..i]);
                }
                // It would be a function.
                if b.get(i) == Some(&b'(') {
                    return unsupported("a media query that interpolation makes invalid");
                }
                words.push(word.into());
                continue;
            } else {
                return unsupported("a media query that interpolation makes invalid");
            }
            words.push(s[start..i].into());
        }
        let mut q =
            Query { modifier: String::new(), kind: String::new(), conditions: Vec::new(), all: true, text: 0 };
        let mut rest = &words[..];
        let condition = |w: &str| w.starts_with('(');
        let is = |w: &str, k: &str| w.eq_ignore_ascii_case(k);
        if rest.is_empty() {
            return unsupported("a media query that interpolation makes invalid");
        }
        if !condition(&rest[0]) {
            if is(&rest[0], "not") && rest.get(1).is_some_and(|w| condition(w)) {
                return unsupported("`not` before a media condition");
            }
            if rest.get(1).is_some_and(|w| !condition(w) && !is(w, "and")) {
                q.modifier = rest[0].clone().into_owned();
                rest = &rest[1..];
            }
            q.kind = rest[0].clone().into_owned();
            rest = &rest[1..];
            if rest.is_empty() {
                q.text = v.intern(&q.print());
                return Ok(q);
            }
            if !is(&rest[0], "and") {
                return unsupported("a media query that interpolation makes invalid");
            }
            rest = &rest[1..];
        }
        for (i, w) in rest.iter().enumerate() {
            if i % 2 == 0 {
                if !condition(w) {
                    return unsupported("this media condition");
                }
                let inner = w[1..].trim_start();
                if inner.starts_with('(') || inner.get(..3).is_some_and(|n| n.eq_ignore_ascii_case("not")) {
                    return unsupported("nested media conditions");
                }
                q.conditions.push(w.clone().into_owned());
            } else if is(w, "or") && (i == 1 || !q.all) && q.kind.is_empty() {
                q.all = false;
            } else if !is(w, "and") || !q.all {
                return unsupported("a media query that interpolation makes invalid");
            }
        }
        if rest.len() % 2 == 0 {
            return unsupported("a media query that interpolation makes invalid");
        }
        q.text = v.intern(&q.print());
        Ok(q)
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

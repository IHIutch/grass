//! Media queries: parsing evaluated text and merging nested queries.

use crate::values::*;

#[derive(Clone, PartialEq, Eq)]
pub struct Query {
    modifier: String,
    kind: String,
    conditions: Vec<String>,
    /// Joined with `and` rather than `or`.
    all: bool,
    /// The query as printed.
    pub text: u32,
}

#[derive(Default)]
pub struct MediaTable {
    pub lists: Vec<Vec<Query>>,
    /// Each list as printed.
    pub texts: Vec<u32>,
    /// Text id to index in `lists`.
    pub by_text: Vec<(u32, u32)>,
}

pub enum Merged {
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
    /// Parses evaluated query text; returns an index into `media.lists`.
    pub fn parse_media<'a>(&mut self, strs: &mut Strs<'a>, text: u32) -> R<u32> {
        if let Some(&(_, id)) = self.by_text.iter().find(|m| m.0 == text) {
            return Ok(id);
        }
        let s = strs.get(text);
        let mut queries = Vec::new();
        let (mut depth, mut from) = (0, 0);
        for (i, b) in s.bytes().chain([b',']).enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b',' if depth == 0 => {
                    let q = self.parse_query(strs, s[from..i].trim())?;
                    queries.push(q);
                    from = i + 1;
                }
                _ => {}
            }
        }
        let id = self.add_media(strs, queries);
        self.by_text.push((text, id));
        Ok(id)
    }

    fn parse_query<'a>(&mut self, strs: &mut Strs<'a>, s: &str) -> R<Query> {
        // Split into words and parenthesised conditions.
        let mut words: Vec<&str> = Vec::new();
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
                        None => return error("expected \")\"."),
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            } else if is_name(b[i]) {
                while i < b.len() && is_name(b[i]) {
                    i += 1;
                }
            } else {
                return error(format!("Expected media query, was \"{s}\"."));
            }
            words.push(&s[start..i]);
        }
        let mut q =
            Query { modifier: String::new(), kind: String::new(), conditions: Vec::new(), all: true, text: 0 };
        let mut rest = &words[..];
        let condition = |w: &str| w.starts_with('(');
        let is = |w: &str, k: &str| w.eq_ignore_ascii_case(k);
        if rest.is_empty() {
            return error("Expected media query.");
        }
        if !condition(rest[0]) {
            if is(rest[0], "not") && rest.get(1).is_some_and(|w| condition(w)) {
                return unsupported("`not` before a media condition");
            }
            if rest.get(1).is_some_and(|w| !condition(w) && !is(w, "and")) {
                q.modifier = rest[0].to_owned();
                rest = &rest[1..];
            }
            q.kind = rest[0].to_owned();
            rest = &rest[1..];
            if rest.is_empty() {
                q.text = strs.intern(&q.print());
                return Ok(q);
            }
            if !is(rest[0], "and") {
                return error("expected \"and\".");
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
                q.conditions.push((*w).to_owned());
            } else if is(w, "or") && (i == 1 || !q.all) && q.kind.is_empty() {
                q.all = false;
            } else if !is(w, "and") || !q.all {
                return error("expected \"and\" or \"or\".");
            }
        }
        if rest.len() % 2 == 0 {
            return error("expected media condition in parentheses.");
        }
        q.text = strs.intern(&q.print());
        Ok(q)
    }

    /// Merges the queries of a nested rule into those around it. Returns the
    /// new list, or NONE if nothing can match, and every query it came from.
    /// `None` when CSS cannot express the result.
    pub fn merge_media<'a>(&mut self, strs: &mut Strs<'a>, outer: u32, inner: u32, mut sources: Vec<u32>) -> Option<(u32, Vec<u32>)> {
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
            q.text = strs.intern(&q.print());
        }
        for list in [outer, inner] {
            sources.extend(self.lists[list as usize].iter().map(|q| q.text));
        }
        Some((self.add_media(strs, out), sources))
    }

    fn add_media<'a>(&mut self, strs: &mut Strs<'a>, queries: Vec<Query>) -> u32 {
        let text = queries.iter().map(|q| strs.get(q.text)).collect::<Vec<_>>().join(", ");
        let text = strs.intern(&text);
        self.lists.push(queries);
        self.texts.push(text);
        self.lists.len() as u32 - 1
    }
}

//! Turns the finished output nodes into CSS.

use super::extend::Changed;
use super::map::{self, Map, Mark, encode};
use super::media::MediaTable;
use super::out::{Kind, Node, Origins, Out};
use super::sel::{Layout, Sels};
use crate::files::Sources;
use crate::values::*;
use std::ops::Range;

pub struct Printer<'e, 'a> {
    v: &'e Values<'a>,
    sels: &'e Sels,
    media: &'e MediaTable,
    out: &'e Out,
    sources: &'e Sources<'a>,
    /// Where the nodes come from, for a source map.
    from: Option<&'e Origins>,
    marks: Vec<Mark>,
    /// See `Paper`.
    ends: Vec<End>,
    /// Whether the CSS is compressed.
    short: bool,
}

/// What a compile printed, for the next one.
#[derive(Default)]
pub struct Paper {
    css: String,
    marks: Vec<Mark>,
    ends: Vec<End>,
    /// The rules that `@extend` changed, with their selectors.
    pub changed: Changed,
}

/// How long these are after a node.
#[derive(Clone, Copy, Default)]
struct End {
    node: u32,
    css: u32,
    marks: u32,
}

impl Paper {
    fn before(&self, i: usize) -> End {
        if i == 0 { End::default() } else { self.ends[i - 1] }
    }

    /// The first of these nodes that is visible.
    fn shown(&self, mut nodes: impl Iterator<Item = usize>) -> Option<usize> {
        nodes.find(|&i| self.ends[i].css > self.before(i).css)
    }
}

impl<'e, 'a> Printer<'e, 'a> {
    pub fn new(
        v: &'e Values<'a>,
        sels: &'e Sels,
        media: &'e MediaTable,
        out: &'e Out,
        sources: &'e Sources<'a>,
    ) -> Self {
        let (from, short) = (out.map.as_ref(), out.short);
        Printer { v, sels, media, out, sources, from, marks: room(), ends: Vec::new(), short }
    }

    /// Prints the nodes of `order` and what is in them. If another compile may
    /// follow, this gets what the `last` one printed and the nodes that are
    /// different now.
    pub fn print(mut self, order: &[u32], mut last: Option<(&mut Paper, Table<u32, ()>)>) -> R<(String, Option<Map>)> {
        let mut out = String::with_capacity(self.out.text.len() * 3 / 2 + 1024);
        let mut previous: Option<Node> = None;
        // Copies what comes before the first difference, and what comes after
        // the first node that is visible behind the last one.
        let (mut start, mut end, mut rest) = (0, order.len(), 0..0);
        if let Some((last, other)) = &last {
            let count = last.ends.len();
            let same = |(new, old): &(&u32, &End)| **new == old.node && !other.contains_key(new);
            start = order.iter().zip(&last.ends).take_while(same).count();
            let most = count.min(end) - start;
            let same = order.iter().rev().zip(last.ends.iter().rev()).take(most).take_while(same).count();
            if let Some(shown) = last.shown(count - same..count) {
                rest = shown + 1..count;
                end -= rest.len();
            }
            self.copy(&mut out, last, 0..start, &mut previous);
        }
        for &id in &order[start..end] {
            let node = self.out.nodes[id as usize];
            if self.visible(&node) {
                self.write_next(&mut out, id, node, &mut previous)?;
            }
            if last.is_some() {
                self.ends.push(End { node: id, css: out.len() as u32, marks: self.marks.len() as u32 });
            }
        }
        if let Some((last, _)) = &mut last {
            self.copy(&mut out, last, rest, &mut previous);
            (last.css, last.ends) = (out.clone(), std::mem::take(&mut self.ends));
        }
        if let Some(p) = previous {
            if p.kind.takes_semicolon() && !self.short {
                out.push(';');
            }
            out.push('\n');
        }
        let css = out;
        let ascii = css.is_ascii();
        let (charset, skipped) = match (ascii, self.short) {
            (true, _) => ("", [0, 0]),
            (false, true) => ("\u{feff}", [0, 1]),
            (false, false) => ("@charset \"UTF-8\";\n", [1, 0]),
        };
        let map = self.from.map(|_| encode(&css, &self.marks, self.sources, skipped));
        if let Some((last, _)) = last {
            last.marks = self.marks;
        }
        Ok((if ascii { css } else { format!("{charset}{css}") }, map))
    }

    /// Prints these nodes as the last time.
    fn copy(&mut self, out: &mut String, last: &Paper, nodes: Range<usize>, previous: &mut Option<Node>) {
        let (from, to) = (last.before(nodes.start), last.before(nodes.end));
        let (at, mark) = (out.len() as u32, self.marks.len() as u32);
        out.push_str(&last.css[from.css as usize..to.css as usize]);
        let marks = last.marks[from.marks as usize..to.marks as usize].iter();
        self.marks.extend(marks.map(|m| Mark { at: m.at - from.css + at, ..*m }));
        let ends = last.ends[nodes.clone()].iter();
        self.ends.extend(ends.map(|e| End { css: e.css - from.css + at, marks: e.marks - from.marks + mark, ..*e }));
        if let Some(i) = last.shown(nodes.rev()) {
            *previous = Some(self.out.nodes[last.ends[i].node as usize]);
        }
    }

    /// Writes a visible node after the previous one.
    #[inline(always)]
    fn write_next(&mut self, out: &mut String, id: u32, node: Node, previous: &mut Option<Node>) -> R<()> {
        let trails = previous.is_some_and(|p| self.trails(&node, &p));
        if let Some(p) = previous {
            if self.takes_semicolon(p.kind) {
                out.push(';');
            }
            if self.short {
            } else if trails {
                out.push(' ');
            } else {
                out.push('\n');
                if p.group_end {
                    out.push('\n');
                }
            }
        }
        *previous = Some(node);
        self.write_node(out, id, &node, trails)
    }

    /// Whether a semicolon goes between a node and the next one.
    fn takes_semicolon(&self, kind: Kind) -> bool {
        kind.takes_semicolon() || self.short && kind == Kind::Text
    }

    fn visible(&self, n: &Node) -> bool {
        match n.kind {
            Kind::Rule if self.sels.sel_invisible(n.a) => false,
            Kind::Rule | Kind::Media | Kind::Supports | Kind::Keyframe => {
                let mut at = n.first;
                while at != NONE {
                    let c = &self.out.nodes[at as usize];
                    if c.kind == Kind::Text || self.visible(c) {
                        return true;
                    }
                    at = c.next;
                }
                false
            }
            // Compressed CSS only keeps those that start with `/*!`.
            Kind::Comment if self.short => self.out.text[n.a as usize..n.b as usize].starts_with("/*!"),
            _ => true,
        }
    }

    /// Whether `n` is a comment on the line of what is printed before it, or
    /// of the block that it is the first thing in.
    #[inline]
    fn trails(&self, n: &Node, before: &Node) -> bool {
        n.kind == Kind::Comment && !self.short && self.sources.trails(n.span, before.span)
    }

    /// What is written next comes from the offset `source`.
    fn mark(&mut self, out: &str, source: u32) {
        if self.from.is_some() {
            self.marks.push(Mark { at: out.len() as u32, source });
        }
    }

    /// The same for the declarations or the comment `n`, whose text begins at
    /// `start` here.
    fn mark_text(&mut self, out: &str, id: u32, n: &Node, start: usize) {
        let Some(from) = self.from else { return };
        if n.kind == Kind::Comment {
            self.marks.push(Mark { at: start as u32, source: n.span.0 });
            map::mark_lines(&mut self.marks, out, start);
            return;
        }
        let [first, end] = from.nodes[id as usize];
        let inside = &from.marks[first as usize..end as usize];
        self.marks.extend(inside.iter().map(|m| Mark { at: m.at - n.a + start as u32, source: m.source }));
    }

    /// Writes the node `n`, which has this id.
    fn write_node(&mut self, out: &mut String, id: u32, n: &Node, trails: bool) -> R<()> {
        let start = out.len();
        match n.kind {
            Kind::Text => {
                if let Some((_, e)) = self.out.invalid.iter().find(|i| n.a < i.0 && i.0 <= n.b) {
                    return error_at(e.message.clone(), e.marks.clone().expect("a place"));
                }
                out.push_str(&self.out.text[n.a as usize..n.b as usize]);
                self.mark_text(out, id, n, start);
                return Ok(());
            }
            Kind::Comment => {
                let text = &self.out.text[n.a as usize..n.b as usize];
                if trails {
                    // On the line of something else, none of its lines is
                    // indented.
                    for (i, line) in text.split('\n').enumerate() {
                        if i > 0 {
                            out.push('\n');
                        }
                        out.push_str(line.get(n.depth as usize * 2..).unwrap_or_default());
                    }
                } else {
                    out.push_str(text);
                }
                self.mark_text(out, id, n, start);
                return Ok(());
            }
            _ => indent(out, n.depth as usize),
        }
        let [whole, value] = self.from.map_or([0; 2], |from| from.nodes[id as usize]);
        self.mark(out, whole);
        let start = out.len();
        match n.kind {
            Kind::Rule => {
                let layout = if self.short { Layout::Short } else { Layout::Printed(n.depth as usize) };
                self.sels.write_selector(self.v, out, n.a, layout);
            }
            Kind::Import if self.short => self.write_short_import(out, self.v.text(n.a))?,
            Kind::Keyframe if self.short => put(out, &self.v.text(n.a).replace(", ", ",")),
            Kind::Media if self.short => {
                put(out, "@media");
                self.media.write_short(out, n.b);
            }
            Kind::Media => {
                put(out, "@media ");
                put(out, self.v.text(n.a));
            }
            Kind::Supports => {
                let text = self.v.text(n.a);
                put(out, if self.short && text.starts_with('(') { "@supports" } else { "@supports " });
                self.mark(out, value);
                put(out, text);
            }
            Kind::At | Kind::AtLeaf if self.from.is_some() => {
                let (name, rest) = self.v.text(n.a).split_once(' ').unwrap_or((self.v.text(n.a), ""));
                put(out, name);
                if !rest.is_empty() {
                    out.push(' ');
                    self.mark(out, value);
                    put(out, rest);
                }
            }
            _ => put(out, self.v.text(n.a)),
        }
        if self.from.is_some() {
            map::mark_lines(&mut self.marks, out, start);
        }
        if n.kind.takes_semicolon() {
            return Ok(());
        }
        put(out, if self.short { "{" } else { " {" });
        let mut previous = None::<Node>;
        // Whether all there is so far is a comment on the line of the brace.
        let mut only = false;
        let mut at = n.first;
        while at != NONE {
            let child_id = at;
            let child = self.out.nodes[at as usize];
            at = child.next;
            if !self.visible(&child) {
                continue;
            }
            let trails = self.trails(&child, previous.as_ref().unwrap_or(n));
            if previous.is_some_and(|p| self.takes_semicolon(p.kind)) {
                out.push(';');
            }
            if !self.short {
                out.push(if trails { ' ' } else { '\n' });
            }
            self.write_node(out, child_id, &child, trails)?;
            only = trails && previous.is_none();
            previous = Some(child);
        }
        if let Some(p) = previous.filter(|_| !self.short) {
            if p.kind.takes_semicolon() {
                out.push(';');
            }
            if only {
                out.push(' ');
            } else {
                out.push('\n');
                indent(out, n.depth as usize);
            }
        }
        out.push('}');
        Ok(())
    }

    /// Writes an `@import` as a string, without the spaces around it.
    fn write_short_import(&self, out: &mut String, text: &str) -> R<()> {
        let url = text.strip_prefix("@import ").unwrap();
        let end = url_end(url);
        put(out, "@import");
        match url[..end].strip_prefix("url(").map(|rest| &rest[..rest.len() - 1]) {
            None => put(out, &url[..end]),
            Some("") => return unsupported("an empty URL"),
            Some(string) if string.starts_with(['"', '\'']) => put(out, string),
            Some(bare) => write_quoted(out, bare, Form::Short),
        }
        put(out, url[end..].trim_start());
        Ok(())
    }
}

/// Where the string or the function that `url` starts with ends.
fn url_end(url: &str) -> usize {
    let (mut depth, mut quote) = (0, None);
    let mut bytes = url.bytes().enumerate();
    while let Some((i, c)) = bytes.next() {
        match c {
            b'\\' => _ = bytes.next(),
            _ if quote.is_some_and(|q| q != c) => {}
            b'"' | b'\'' => quote = if quote.is_some() { None } else { Some(c) },
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => continue,
        }
        if depth == 0 && quote.is_none() {
            return i + 1;
        }
    }
    url.len()
}

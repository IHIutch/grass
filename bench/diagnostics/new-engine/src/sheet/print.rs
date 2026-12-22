//! Turns the finished output nodes into CSS.

use super::map::{self, encode, Map, Mark};
use super::out::{Kind, Node, Origins, Out};
use super::sel::Sels;
use crate::files::Sources;
use crate::values::*;

pub fn print(v: &Values, sels: &Sels, out: &Out, sources: &Sources) -> R<(String, Option<Map>)> {
    if let Some(from) = &out.map {
        Printer::<true> { v, sels, out, sources, from, marks: Vec::with_capacity(out.nodes.len() + from.marks.len()) }.print()
    } else {
        Printer::<false> { v, sels, out, sources, from: &Origins::default(), marks: Vec::new() }.print()
    }
}

struct Printer<'e, 'a, const MAP: bool> {
    v: &'e Values<'a>,
    sels: &'e Sels,
    out: &'e Out,
    sources: &'e Sources<'a>,
    from: &'e Origins,
    marks: Vec<Mark>,
}

impl<const MAP: bool> Printer<'_, '_, MAP> {
    fn print(mut self) -> R<(String, Option<Map>)> {
        let mut out = Vec::with_capacity(self.out.text.len() * 3 / 2 + 1024);
        let mut previous: Option<Node> = None;
        let mut at = self.out.nodes[0].first;
        while at != NONE {
            let id = at;
            let node = self.out.nodes[at as usize];
            at = node.next;
            if !self.visible(&node) {
                continue;
            }
            let trails = previous.is_some_and(|p| self.trails(&node, &p));
            if let Some(p) = previous {
                if p.kind.takes_semicolon() {
                    out.push(b';');
                }
                if trails {
                    out.push(b' ');
                } else {
                    out.push(b'\n');
                    if p.group_end {
                        out.push(b'\n');
                    }
                }
            }
            self.write_node(&mut out, id, &node, trails)?;
            previous = Some(node);
        }
        if let Some(p) = previous {
            if p.kind.takes_semicolon() {
                out.push(b';');
            }
            out.push(b'\n');
        }
        // SAFETY: everything written came from `str`s, never cut inside a
        // character.
        let css = unsafe { String::from_utf8_unchecked(out) };
        let ascii = css.is_ascii();
        let map = MAP.then(|| encode(css.as_bytes(), &self.marks, self.sources, usize::from(!ascii)));
        Ok((if ascii { css } else { format!("@charset \"UTF-8\";\n{css}") }, map))
    }

    fn visible(&self, n: &Node) -> bool {
        match n.kind {
            Kind::Rule if self.sels.sel_invisible(n.a) => false,
            Kind::Rule | Kind::Media | Kind::Supports | Kind::Keyframe => {
                let mut at = n.first;
                while at != NONE {
                    let c = &self.out.nodes[at as usize];
                    if matches!(c.kind, Kind::Text) || self.visible(c) {
                        return true;
                    }
                    at = c.next;
                }
                false
            }
            _ => true,
        }
    }

    /// Whether `n` is a comment on the line of what is printed before it, or
    /// of the block that it is the first thing in.
    #[inline]
    fn trails(&self, n: &Node, before: &Node) -> bool {
        n.kind == Kind::Comment && self.sources.trails(n.span, before.span)
    }

    /// What is written next comes from the offset `source`.
    #[inline(always)]
    fn mark(&mut self, out: &[u8], source: u32) {
        if MAP {
            self.marks.push(Mark { at: out.len() as u32, source });
        }
    }

    /// The same for the declarations or the comment `n`, whose text begins at
    /// `start` here.
    fn mark_text(&mut self, out: &[u8], n: &Node, start: usize) {
        if n.kind == Kind::Comment {
            self.marks.push(Mark { at: start as u32, source: n.span.0 });
            map::mark_lines(&mut self.marks, out, start);
            return;
        }
        let marks = &self.from.marks;
        let first = marks.partition_point(|m| m.at < n.a);
        let inside = marks[first..].iter().take_while(|m| m.at < n.b);
        self.marks.extend(inside.map(|m| Mark { at: m.at - n.a + start as u32, source: m.source }));
    }

    /// Writes the node `n`, which has this id.
    fn write_node(&mut self, out: &mut Vec<u8>, id: u32, n: &Node, trails: bool) -> R<()> {
        let start = out.len();
        match n.kind {
            Kind::Text => {
                if let Some((_, e)) = self.out.invalid.iter().find(|i| n.a < i.0 && i.0 <= n.b) {
                    return error_at(e.message.clone(), e.marks.clone().expect("a place"));
                }
                out.extend_from_slice(&self.out.text[n.a as usize..n.b as usize]);
                if MAP {
                    self.mark_text(out, n, start);
                }
                return Ok(());
            }
            Kind::Comment => {
                let text = &self.out.text[n.a as usize..n.b as usize];
                if trails {
                    // On the line of something else, none of its lines is
                    // indented.
                    for (i, line) in text.split(|&b| b == b'\n').enumerate() {
                        if i > 0 {
                            out.push(b'\n');
                        }
                        out.extend_from_slice(line.get(n.depth as usize * 2..).unwrap_or_default());
                    }
                } else {
                    out.extend_from_slice(text);
                }
                if MAP {
                    self.mark_text(out, n, start);
                }
                return Ok(());
            }
            _ => indent(out, n.depth as usize),
        }
        let [whole, value] = if MAP { self.from.nodes[id as usize] } else { [0; 2] };
        self.mark(out, whole);
        let start = out.len();
        match n.kind {
            Kind::Rule => self.sels.write_rule_selector(self.v, out, n.a, n.depth as usize)?,
            Kind::Media => {
                put(out, b"@media ");
                put(out, self.v.text(n.a).as_bytes());
            }
            Kind::Supports => {
                put(out, b"@supports ");
                self.mark(out, value);
                put(out, self.v.text(n.a).as_bytes());
            }
            Kind::At | Kind::AtLeaf if MAP => {
                let (name, rest) = self.v.text(n.a).split_once(' ').unwrap_or((self.v.text(n.a), ""));
                put(out, name.as_bytes());
                if !rest.is_empty() {
                    out.push(b' ');
                    self.mark(out, value);
                    put(out, rest.as_bytes());
                }
            }
            _ => put(out, self.v.text(n.a).as_bytes()),
        }
        if MAP {
            map::mark_lines(&mut self.marks, out, start);
        }
        if n.kind.takes_semicolon() {
            return Ok(());
        }
        put(out, b" {");
        let mut previous = None::<Node>;
        // Whether all there is so far is a comment on the line of the brace.
        let mut only = false;
        let mut at = n.first;
        while at != NONE {
            let child_id = at;
            let child = self.out.nodes[at as usize];
            at = child.next;
            if child.kind != Kind::Text && !self.visible(&child) {
                continue;
            }
            let trails = self.trails(&child, previous.as_ref().unwrap_or(n));
            if previous.is_some_and(|p| p.kind.takes_semicolon()) {
                out.push(b';');
            }
            out.push(if trails { b' ' } else { b'\n' });
            self.write_node(out, child_id, &child, trails)?;
            only = trails && previous.is_none();
            previous = Some(child);
        }
        if let Some(p) = previous {
            if p.kind.takes_semicolon() {
                out.push(b';');
            }
            if only {
                out.push(b' ');
            } else {
                out.push(b'\n');
                indent(out, n.depth as usize);
            }
        }
        out.push(b'}');
        Ok(())
    }
}

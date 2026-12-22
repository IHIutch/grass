//! Turns the finished output nodes into CSS.

use super::out::{Kind, Node, Out};
use super::sel::Sels;
use crate::files::Sources;
use crate::values::*;

pub fn print(v: &Values, sels: &Sels, out: &Out, sources: &Sources) -> R<String> {
    Printer { v, sels, out, sources }.print()
}

struct Printer<'e, 'a> {
    v: &'e Values<'a>,
    sels: &'e Sels,
    out: &'e Out,
    sources: &'e Sources<'a>,
}

impl Printer<'_, '_> {
    fn print(&self) -> R<String> {
        let mut out = Vec::with_capacity(self.out.text.len() * 3 / 2 + 1024);
        let mut previous: Option<Node> = None;
        let mut at = self.out.nodes[0].first;
        while at != NONE {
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
            self.write_node(&mut out, &node, trails)?;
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
        if css.is_ascii() {
            Ok(css)
        } else {
            Ok(format!("@charset \"UTF-8\";\n{css}"))
        }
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

    fn write_node(&self, out: &mut Vec<u8>, n: &Node, trails: bool) -> R<()> {
        match n.kind {
            Kind::Text => {
                if let Some((_, e)) = self.out.invalid.iter().find(|i| n.a < i.0 && i.0 <= n.b) {
                    return error_at(e.message.clone(), e.marks.clone().expect("a place"));
                }
                out.extend_from_slice(&self.out.text[n.a as usize..n.b as usize]);
                return Ok(());
            }
            Kind::Comment => {
                let text = &self.out.text[n.a as usize..n.b as usize];
                if !trails {
                    out.extend_from_slice(text);
                    return Ok(());
                }
                // On the line of something else, none of its lines is indented.
                for (i, line) in text.split(|&b| b == b'\n').enumerate() {
                    if i > 0 {
                        out.push(b'\n');
                    }
                    out.extend_from_slice(line.get(n.depth as usize * 2..).unwrap_or_default());
                }
                return Ok(());
            }
            _ => indent(out, n.depth as usize),
        }
        match n.kind {
            Kind::Rule => self.sels.write_rule_selector(self.v, out, n.a, n.depth as usize)?,
            Kind::Media => {
                put(out, b"@media ");
                put(out, self.v.text(n.a).as_bytes());
            }
            Kind::Supports => {
                put(out, b"@supports ");
                put(out, self.v.text(n.a).as_bytes());
            }
            _ => put(out, self.v.text(n.a).as_bytes()),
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
            self.write_node(out, &child, trails)?;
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

//! Turns the finished output nodes into CSS.

use super::out::{Kind, Node, Out};
use super::sel::Sels;
use crate::values::*;

pub fn print(v: &Values, sels: &Sels, out: &Out) -> R<String> {
    Printer { v, sels, out }.print()
}

struct Printer<'e, 'a> {
    v: &'e Values<'a>,
    sels: &'e Sels,
    out: &'e Out,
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
            if let Some(p) = previous {
                if p.kind == Kind::AtLeaf {
                    out.push(b';');
                }
                if node.trailing {
                    out.push(b' ');
                } else {
                    out.push(b'\n');
                    if p.group_end {
                        out.push(b'\n');
                    }
                }
            }
            self.write_node(&mut out, &node)?;
            previous = Some(node);
        }
        if let Some(p) = previous {
            if p.kind == Kind::AtLeaf {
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

    fn write_node(&self, out: &mut Vec<u8>, n: &Node) -> R<()> {
        match n.kind {
            Kind::Text => {
                out.extend_from_slice(&self.out.text[n.a as usize..n.b as usize]);
                return Ok(());
            }
            Kind::Comment => {
                let text = &self.out.text[n.a as usize..n.b as usize];
                let skip = if n.trailing { n.depth as usize * 2 } else { 0 };
                out.extend_from_slice(&text[skip..]);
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
        if n.kind == Kind::AtLeaf {
            return Ok(());
        }
        put(out, b" {");
        let (mut previous, mut count) = (None::<Node>, 0);
        let mut at = n.first;
        while at != NONE {
            let child = self.out.nodes[at as usize];
            at = child.next;
            if child.kind != Kind::Text && !self.visible(&child) {
                continue;
            }
            if previous.is_some_and(|p| p.kind == Kind::AtLeaf) {
                out.push(b';');
            }
            out.push(if child.trailing { b' ' } else { b'\n' });
            self.write_node(out, &child)?;
            previous = Some(child);
            count += 1;
        }
        if let Some(p) = previous {
            if p.kind == Kind::AtLeaf {
                out.push(b';');
            }
            if count == 1 && p.trailing {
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

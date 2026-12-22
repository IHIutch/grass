//! Output. Declarations are written once, as final text, into one buffer.
//! A flat table of nodes says how the pieces nest, because Sass places a
//! nested rule relative to its siblings, not in the order text is produced.
//! Selectors stay as ids until the end, when every `@extend` is known.

use super::extend::{Extend, ModuleGraph};
use super::media::MediaTable;
use super::sel::Sels;
use crate::values::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Root,
    /// Declarations: `a..b` is a range of `text`.
    Text,
    /// Comment: `a..b` as for Text.
    Comment,
    /// `a` is a selector id. `b` is the node this is a copy of, or NONE.
    Rule,
    /// `a` is the string id of the query list.
    Media,
    /// `a` is the string id of the condition.
    Supports,
    /// `a` is the string id of everything from the `@` to the block.
    At,
    /// An at-rule that ends with a semicolon.
    AtLeaf,
    /// `a` is the string id of the keyframe selector.
    Keyframe,
}

#[derive(Clone, Copy)]
pub struct Node {
    pub kind: Kind,
    pub depth: u8,
    pub group_end: bool,
    /// For comments: starts on the line where the previous node ended.
    pub trailing: bool,
    pub parent: u32,
    pub next: u32,
    pub first: u32,
    pub last: u32,
    pub a: u32,
    pub b: u32,
}

pub const ROOT: u32 = 0;

pub struct Out {
    pub text: Vec<u8>,
    pub nodes: Vec<Node>,
}

const SPACES: [u8; 64] = [b' '; 64];

pub fn indent(out: &mut Vec<u8>, depth: usize) {
    let mut n = depth * 2;
    while n > 64 {
        out.extend_from_slice(&SPACES);
        n -= 64;
    }
    out.extend_from_slice(&SPACES[..n]);
}

impl Default for Out {
    fn default() -> Self {
        Self::new()
    }
}

impl Out {
    pub fn new() -> Self {
        let mut nodes = Vec::with_capacity(4096);
        nodes.push(Node {
            kind: Kind::Root,
            depth: 0,
            group_end: false,
            trailing: false,
            parent: NONE,
            next: NONE,
            first: NONE,
            last: NONE,
            a: 0,
            b: 0,
        });
        Out { text: Vec::with_capacity(256 * 1024), nodes }
    }

    pub fn add(&mut self, parent: u32, kind: Kind, a: u32, b: u32) -> u32 {
        let id = self.nodes.len() as u32;
        let p = &mut self.nodes[parent as usize];
        let depth = if parent == ROOT { 0 } else { p.depth + 1 };
        let last = std::mem::replace(&mut p.last, id);
        if last == NONE {
            p.first = id;
        } else {
            self.nodes[last as usize].next = id;
        }
        self.nodes.push(Node {
            kind,
            depth,
            group_end: false,
            trailing: false,
            parent,
            next: NONE,
            first: NONE,
            last: NONE,
            a,
            b,
        });
        id
    }

    /// An empty copy of `node`, placed last in the same parent.
    pub fn copy(&mut self, node: u32) -> u32 {
        let n = self.nodes[node as usize];
        let origin = if n.kind == Kind::Rule && n.b == NONE { node } else { n.b };
        let id = self.add(n.parent, n.kind, n.a, origin);
        self.nodes[id as usize].group_end = n.group_end;
        id
    }
}

/// The stylesheet that a compile builds: selectors, media queries, `@extend`s
/// and output nodes. Its methods get the text table, and know no other value.
pub struct Sheet {
    pub sels: Sels,
    pub media: MediaTable,
    pub out: Out,
    pub(super) extends: Vec<Extend>,
}

impl Sheet {
    pub fn new() -> Self {
        Sheet { sels: Sels::new(), media: MediaTable::default(), out: Out::new(), extends: Vec::new() }
    }

    /// Whether anything visible follows `node` in its parent.
    #[inline]
    fn has_following(&self, node: u32) -> R<bool> {
        if self.out.nodes[node as usize].next == NONE {
            return Ok(false);
        }
        let any = |extended: bool| {
            let mut at = self.out.nodes[node as usize].next;
            while at != NONE {
                if self.node_counts(at, extended) {
                    return true;
                }
                at = self.out.nodes[at as usize].next;
            }
            false
        };
        // Extensions so far may have revealed a placeholder rule, but they are
        // only applied at the end.
        let visible = any(false);
        if !visible && !self.extends.is_empty() && any(true) {
            return unsupported("a rule after an at-rule with an extended placeholder");
        }
        Ok(visible)
    }

    /// Visibility while the stylesheet still runs, with or without the rules
    /// that only an `@extend` can reveal.
    fn node_counts(&self, node: u32, extended: bool) -> bool {
        let n = &self.out.nodes[node as usize];
        match n.kind {
            Kind::Rule if !extended && self.sels.sel_invisible(n.a) => false,
            Kind::Rule | Kind::Media | Kind::Supports | Kind::Keyframe => {
                let mut at = n.first;
                while at != NONE {
                    if self.node_counts(at, extended) {
                        return true;
                    }
                    at = self.out.nodes[at as usize].next;
                }
                false
            }
            _ => true,
        }
    }

    /// The node that declarations in `parent` go to, which is a fresh copy
    /// if anything was placed after it, even something that prints nothing.
    #[inline]
    pub fn leaf_parent(&mut self, parent: u32) -> u32 {
        if parent != ROOT && self.out.nodes[parent as usize].next != NONE {
            self.out.copy(parent)
        } else {
            parent
        }
    }

    /// Adds a block below `parent`, first climbing out of nodes that the
    /// block cannot nest in.
    pub fn add_block(&mut self, mut parent: u32, kind: Kind, a: u32, b: u32, through: impl Fn(&Self, u32) -> bool) -> R<u32> {
        while parent != ROOT && through(self, parent) {
            parent = self.out.nodes[parent as usize].parent;
        }
        if parent != ROOT && self.has_following(parent)? {
            let p = self.out.nodes[parent as usize];
            let last = self.out.nodes[p.parent as usize].last;
            let l = self.out.nodes[last as usize];
            parent = if l.kind == Kind::Media && p.kind == Kind::Media && l.a == p.a {
                last
            } else {
                self.out.copy(parent)
            };
        }
        Ok(self.out.add(parent, kind, a, b))
    }

    #[inline]
    pub fn is_rule_node(&self, node: u32) -> bool {
        self.out.nodes[node as usize].kind == Kind::Rule
    }

    // ---- final assembly -------------------------------------------------

    pub fn finish(&mut self, strs: &mut Strs, modules: impl FnOnce() -> ModuleGraph) -> R<String> {
        self.run_extends(strs, modules)?;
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
            self.write_node(strs, &mut out, &node)?;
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

    fn write_node<'a>(&self, strs: &Strs<'a>, out: &mut Vec<u8>, n: &Node) -> R<()> {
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
            Kind::Rule => self.sels.write_rule_selector(strs, out, n.a, n.depth as usize)?,
            Kind::Media => {
                put(out, b"@media ");
                put(out, strs.get(n.a).as_bytes());
            }
            Kind::Supports => {
                put(out, b"@supports ");
                put(out, strs.get(n.a).as_bytes());
            }
            _ => put(out, strs.get(n.a).as_bytes()),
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
            self.write_node(strs, out, &child)?;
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

//! Output. Declarations are written once, as final text, into one buffer.
//! A flat table of nodes says how the pieces nest, because Sass places a
//! nested rule relative to its siblings, not in the order text is produced.
//! Selectors stay as ids until the end, when every `@extend` is known.


use super::map::Mark;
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
    /// The same for `@import`, which goes to the top.
    Import,
    /// `a` is the string id of the keyframe selector.
    Keyframe,
}

impl Kind {
    /// Whether a semicolon follows it if anything else does.
    pub fn takes_semicolon(self) -> bool {
        matches!(self, Kind::AtLeaf | Kind::Import)
    }
}

#[derive(Clone, Copy)]
pub struct Node {
    pub kind: Kind,
    pub depth: u8,
    pub group_end: bool,
    pub parent: u32,
    pub next: u32,
    pub first: u32,
    pub last: u32,
    pub a: u32,
    pub b: u32,
    /// Where it was written. For Text, only the end of the last one counts.
    pub span: Span,
}

pub const ROOT: u32 = 0;

pub struct Out {
    pub text: Vec<u8>,
    pub nodes: Vec<Node>,
    /// Declarations without a valid value: where each ends in the text, and
    /// the error if it is printed.
    pub invalid: Vec<(u32, Box<Error>)>,
    /// What a source map needs.
    pub map: Option<Origins>,
}

/// Offsets in the program.
#[derive(Default)]
pub struct Origins {
    /// Where the next thing to print comes from: a block or a statement and
    /// its value, or the name and the value of a declaration.
    pub next: [u32; 2],
    /// The same for each node. For a Text, the first and the end of its marks.
    pub nodes: Vec<[u32; 2]>,
    /// For the names and values of declarations, by their place in the text.
    pub marks: Vec<Mark>,
}

impl Out {
    pub fn new(maps: bool) -> Self {
        let mut nodes = Vec::with_capacity(4096);
        nodes.push(Node {
            kind: Kind::Root,
            depth: 0,
            group_end: false,
            parent: NONE,
            next: NONE,
            first: NONE,
            last: NONE,
            a: 0,
            b: 0,
            span: Span(0, 0),
        });
        Out { text: Vec::with_capacity(256 * 1024), nodes, invalid: Vec::new(), map: maps.then(|| Origins { nodes: vec![[0; 2]], ..Origins::default() }) }
    }

    pub fn add(&mut self, parent: u32, kind: Kind, a: u32, b: u32, span: Span) -> u32 {
        let id = self.add_aside(parent, kind, a, b, span);
        let p = &mut self.nodes[parent as usize];
        let last = std::mem::replace(&mut p.last, id);
        if last == NONE {
            p.first = id;
        } else {
            self.nodes[last as usize].next = id;
        }
        id
    }

    /// Makes a node below `parent` without giving it a place there.
    pub fn add_aside(&mut self, parent: u32, kind: Kind, a: u32, b: u32, span: Span) -> u32 {
        let id = self.nodes.len() as u32;
        let depth = if parent == ROOT { 0 } else { self.nodes[parent as usize].depth + 1 };
        self.nodes.push(Node {
            kind,
            depth,
            group_end: false,
            parent,
            next: NONE,
            first: NONE,
            last: NONE,
            a,
            b,
            span,
        });
        if let Some(map) = &mut self.map {
            map.nodes.push(map.next);
        }
        id
    }

    /// Adds a node that comes from the same place as `node`.
    pub fn add_like(&mut self, parent: u32, node: u32, kind: Kind, a: u32, b: u32) -> u32 {
        let id = self.add(parent, kind, a, b, self.nodes[node as usize].span);
        if let Some(map) = &mut self.map {
            map.nodes[id as usize] = map.nodes[node as usize];
        }
        id
    }

    /// An empty copy of `node`, placed last in the same parent.
    pub fn copy(&mut self, node: u32) -> u32 {
        self.copy_into(self.nodes[node as usize].parent, node)
    }

    /// An empty copy of `node`, placed last in `parent`.
    pub fn copy_into(&mut self, parent: u32, node: u32) -> u32 {
        let n = self.nodes[node as usize];
        let origin = if n.kind == Kind::Rule && n.b == NONE { node } else { n.b };
        self.add_like(parent, node, n.kind, n.a, origin)
    }

    pub fn last_child(&self, node: u32) -> u32 {
        self.nodes[node as usize].last
    }

    /// Puts the nodes at the top level into this order.
    pub fn arrange(&mut self, order: &[u32]) {
        let mut next = NONE;
        for &id in order.iter().rev() {
            self.nodes[id as usize].next = next;
            next = id;
        }
        self.nodes[ROOT as usize].first = next;
        self.nodes[ROOT as usize].last = order.last().copied().unwrap_or(NONE);
    }

    /// The nodes at the top level, in order.
    pub fn top_level(&self) -> impl Iterator<Item = u32> + '_ {
        let id = |id: u32| Some(id).filter(|&id| id != NONE);
        std::iter::successors(id(self.nodes[ROOT as usize].first), move |&at| id(self.nodes[at as usize].next))
    }

    /// The node that declarations in `parent` go to, which is a fresh copy
    /// if anything was placed after it, even something that prints nothing.
    #[inline]
    pub fn leaf_parent(&mut self, parent: u32) -> u32 {
        if parent != ROOT && self.nodes[parent as usize].next != NONE {
            self.copy(parent)
        } else {
            parent
        }
    }

    /// Prints a declaration below `parent`, in the text node before it if
    /// nothing was written since.
    pub fn declaration(&mut self, parent: u32, name: [&[u8]; 2], colon: &[u8], value: &[u8], span: Span) {
        let last = self.nodes[parent as usize].last;
        let here = self.text.len() as u32;
        let open = |n: &Node| n.kind == Kind::Text && n.b == here;
        let node = if last != NONE && open(&self.nodes[last as usize]) {
            last
        } else {
            let node = self.add(parent, Kind::Text, here, here, span);
            if let Some(map) = &mut self.map {
                map.nodes[node as usize] = [map.marks.len() as u32; 2];
            }
            node
        };
        let n = &mut self.nodes[node as usize];
        n.span = span;
        let out = &mut self.text;
        if n.a != n.b {
            out.push(b'\n');
        }
        indent(out, n.depth as usize);
        let name_at = out.len() as u32;
        put(out, name[0]);
        put(out, name[1]);
        out.extend_from_slice(colon);
        if let Some(map) = &mut self.map {
            let [name, value] = map.next;
            map.marks.push(Mark { at: name_at, source: name });
            map.marks.push(Mark { at: out.len() as u32, source: value });
            map.nodes[node as usize][1] += 2;
        }
        put(out, value);
        out.push(b';');
        n.b = out.len() as u32;
    }

    /// Prints a comment that began at `column` below `parent`.
    pub fn comment(&mut self, parent: u32, text: &str, column: usize, span: Span) -> u32 {
        let start = self.text.len() as u32;
        let node = self.add(parent, Kind::Comment, start, start, span);
        let n = &mut self.nodes[node as usize];
        let depth = n.depth as usize;
        let out = &mut self.text;
        indent(out, depth);
        let mut lines = text.split('\n');
        put(out, lines.next().unwrap().as_bytes());
        let rest: Vec<&str> = lines.collect();
        let blank = |l: &str| l.bytes().all(|b| b == b' ' || b == b'\t');
        let spaces = |l: &&str| l.bytes().take_while(|b| matches!(b, b' ' | b'\t')).count();
        let min = rest.iter().filter(|l| !blank(l)).map(spaces).min();
        let min = min.unwrap_or(0).min(column);
        for (i, line) in rest.iter().enumerate() {
            if blank(line) {
                out.push(if i + 1 == rest.len() { b' ' } else { b'\n' });
                continue;
            }
            out.push(b'\n');
            indent(out, depth);
            out.extend_from_slice(&line.as_bytes()[min..]);
        }
        n.b = out.len() as u32;
        node
    }
}

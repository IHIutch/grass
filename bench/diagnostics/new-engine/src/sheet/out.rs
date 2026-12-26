//! Output. Declarations are written once, as final text, into one buffer.
//! A flat table of nodes says how the pieces nest, because Sass places a
//! nested rule relative to its siblings, not in the order text is produced.
//! Selectors stay as ids until the end, when every `@extend` is known.

use super::extend::Changed;
use super::map::{GOES_ON, Mark};
use crate::values::*;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Root,
    /// Declarations: `a..b` is a range of `text`. Each ends with a semicolon,
    /// but in compressed CSS the last one does not.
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
    pub depth: u16,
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

#[derive(Default)]
pub struct Out {
    pub text: String,
    pub nodes: Vec<Node>,
    /// Declarations without a valid value: where each ends in the text, and
    /// the error if it is printed.
    pub invalid: Vec<(u32, Box<Error>)>,
    /// What a source map needs.
    pub map: Option<Origins>,
    /// Whether the CSS is compressed. Then nothing is ever indented.
    pub short: bool,
    /// Whether to note where the first of several declarations comes from: a
    /// node and that.
    pub watched: bool,
    pub first: Vec<(u32, Span)>,
    /// The rules that come from plain CSS, in the order of their nodes.
    pub plain: Vec<u32>,
    /// The rules that are a copy of another one.
    copies: Vec<u32>,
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
    pub fn new(maps: bool, short: bool) -> Self {
        let mut out = Out {
            text: String::with_capacity(1 << 18),
            nodes: room(),
            map: maps.then(Origins::default),
            short,
            ..Out::default()
        };
        out.root();
        out
    }

    /// Adds a root.
    pub fn root(&mut self) -> u32 {
        self.push(Kind::Root, NONE, 0, 0, 0, Span(0, 0))
    }

    /// The `@media` around a node.
    pub fn media(&self, node: u32) -> Option<&Node> {
        let mut n = &self.nodes[node as usize];
        while !matches!(n.kind, Kind::Media | Kind::Root) {
            n = &self.nodes[n.parent as usize];
        }
        (n.kind == Kind::Media).then_some(n)
    }

    pub fn add(&mut self, parent: u32, kind: Kind, a: u32, b: u32, span: Span) -> u32 {
        let id = self.add_aside(parent, kind, a, b, span);
        self.append(parent, id);
        id
    }

    /// Puts a node last in `parent`.
    fn append(&mut self, parent: u32, id: u32) {
        self.append_all(parent, (id, id));
    }

    /// Puts nodes that follow each other last in `parent`: the first and the
    /// last of them, which has none after it.
    pub fn append_all(&mut self, parent: u32, (first, end): (u32, u32)) {
        let p = &mut self.nodes[parent as usize];
        let last = std::mem::replace(&mut p.last, end);
        if last == NONE {
            p.first = first;
        } else {
            self.nodes[last as usize].next = first;
        }
    }

    /// Makes a node below `parent` without giving it a place there.
    pub fn add_aside(&mut self, parent: u32, kind: Kind, a: u32, b: u32, span: Span) -> u32 {
        let depth = self.depth_in(parent);
        self.push(kind, parent, depth, a, b, span)
    }

    fn depth_in(&self, parent: u32) -> u16 {
        let p = &self.nodes[parent as usize];
        if p.kind == Kind::Root || self.short { 0 } else { p.depth + 1 }
    }

    fn push(&mut self, kind: Kind, parent: u32, depth: u16, a: u32, b: u32, span: Span) -> u32 {
        let id = self.nodes.len() as u32;
        if kind == Kind::Rule && b != NONE {
            self.copies.push(id);
        }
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
        let origin = if n.b == NONE { node } else { n.b };
        self.add_like(parent, node, n.kind, n.a, origin)
    }

    /// Whether a rule comes from plain CSS. As in Dart Sass, copies of it do
    /// not.
    pub fn is_plain(&self, rule: u32) -> bool {
        self.plain.binary_search(&rule).is_ok()
    }

    pub fn last_child(&self, node: u32) -> u32 {
        self.nodes[node as usize].last
    }

    /// The rules that get a new selector, copies included, with that.
    pub fn changes(&self, changed: &Changed) -> Vec<(u32, u32)> {
        let copies = self.copies.iter().filter_map(|&copy| Some((copy, *changed.get(&self.nodes[copy as usize].b)?)));
        changed.iter().map(|(&rule, &new)| (rule, new)).chain(copies).collect()
    }

    /// Gives rules new selectors. Returns those that got another one, with the
    /// one before that.
    pub fn change(&mut self, changed: &Changed) -> Vec<(u32, u32)> {
        let new = self.changes(changed);
        let set = |(rule, new)| (rule, std::mem::replace(&mut self.nodes[rule as usize].a, new));
        new.into_iter().map(set).collect()
    }

    /// The selector of a rule after these changes.
    pub fn selector(&self, rule: u32, changed: &Changed) -> u32 {
        let n = &self.nodes[rule as usize];
        changed.get(&if n.b == NONE { rule } else { n.b }).copied().unwrap_or(n.a)
    }

    pub fn children(&self, node: u32) -> impl Iterator<Item = u32> + '_ {
        let id = |id: u32| Some(id).filter(|&id| id != NONE);
        std::iter::successors(id(self.nodes[node as usize].first), move |&at| id(self.nodes[at as usize].next))
    }

    /// The outermost block around a node.
    pub fn outermost(&self, node: u32) -> u32 {
        let around = |&at: &u32| Some(self.nodes[at as usize].parent).filter(|&p| p != NONE);
        std::iter::successors(Some(node), around)
            .take_while(|&at| self.nodes[at as usize].kind != Kind::Root)
            .last()
            .unwrap()
    }

    /// Leaves `node` without children.
    pub fn take_children(&mut self, node: u32) {
        let n = &mut self.nodes[node as usize];
        (n.first, n.last) = (NONE, NONE);
    }

    /// Gives a node without a place one in `parent` after the child `before`,
    /// or before all others if that is NONE.
    pub fn insert_after(&mut self, parent: u32, before: u32, id: u32) {
        let next = match before {
            NONE => std::mem::replace(&mut self.nodes[parent as usize].first, id),
            _ => std::mem::replace(&mut self.nodes[before as usize].next, id),
        };
        self.nodes[id as usize].next = next;
    }

    // ---- in another place -----------------------------------------------

    /// Moves a node to the end of another parent.
    pub fn move_to(&mut self, parent: u32, id: u32) {
        let depth = self.depth_in(parent);
        self.nodes[id as usize].next = NONE;
        self.nodes[id as usize].parent = parent;
        self.append(parent, id);
        self.set_depth(id, depth);
    }

    fn set_depth(&mut self, id: u32, depth: u16) {
        let n = self.nodes[id as usize];
        if n.depth == depth {
            return;
        }
        if matches!(n.kind, Kind::Text | Kind::Comment) {
            self.indent_again(id, depth);
        }
        self.nodes[id as usize].depth = depth;
        for child in self.children(id).collect::<Vec<_>>() {
            self.set_depth(child, depth + 1);
        }
    }

    /// Prints the declarations or the comment `node` again below `parent`.
    pub fn repeat(&mut self, parent: u32, node: u32) -> u32 {
        let n = self.nodes[node as usize];
        let id = self.add_like(parent, node, n.kind, n.a, n.b);
        let depth = std::mem::replace(&mut self.nodes[id as usize].depth, n.depth);
        self.indent_again(id, depth);
        self.nodes[id as usize].depth = depth;
        id
    }

    /// Writes the text of a node again as it is at another depth.
    fn indent_again(&mut self, id: u32, depth: u16) {
        let n = self.nodes[id as usize];
        let start = self.text.len();
        let place = self.write_again((n.a, n.b), n.depth, depth);
        for i in 0..self.invalid.len() {
            let end = self.invalid[i].0;
            if n.a < end && end <= n.b {
                self.invalid.push((place(end).1, self.invalid[i].1.clone()));
            }
        }
        if let (Kind::Text, Some(map)) = (n.kind, &mut self.map) {
            let [first, end] = map.nodes[id as usize];
            let from = map.marks.len() as u32;
            for i in first..end {
                let mark = map.marks[i as usize];
                let (line, at) = place(mark.at);
                map.marks.push(Mark { at: if mark.source == GOES_ON { line } else { at }, ..mark });
            }
            map.nodes[id as usize] = [from, map.marks.len() as u32];
        }
        let n = &mut self.nodes[id as usize];
        (n.a, n.b) = (start as u32, self.text.len() as u32);
    }

    /// Writes lines again that were written at another depth. Returns where the
    /// line of a place in them starts now, and where the place is.
    fn write_again(&mut self, (a, b): (u32, u32), before: u16, depth: u16) -> impl Fn(u32) -> (u32, u32) + use<> {
        // Where each line started and starts now, and what that adds to its
        // places.
        let mut moved: Vec<(u32, u32, u32)> = Vec::new();
        let same = before == depth;
        if same {
            moved.push((a, 0, self.text.len() as u32 - a));
            self.text.extend_from_within(a as usize..b as usize);
        } else {
            let old = self.text[a as usize..b as usize].to_owned();
            let mut at = a;
            for (i, line) in old.split('\n').enumerate() {
                if i > 0 {
                    self.text.push('\n');
                }
                let start = self.text.len() as u32;
                let mut own = line;
                if let Some(rest) = line.get(before as usize * 2..).filter(|_| !line.is_empty()) {
                    indent(&mut self.text, depth as usize);
                    own = rest;
                }
                let from = at + (line.len() - own.len()) as u32;
                moved.push((at, start, self.text.len() as u32 - from));
                self.text.push_str(own);
                at += line.len() as u32 + 1;
            }
        }
        move |at| {
            let (_, line, by) = moved[moved.partition_point(|m| m.0 <= at) - 1];
            (if same { at + by } else { line }, at + by)
        }
    }

    /// The declarations at `text` as the last thing in `parent`, if only they
    /// were printed since there were `nodes`.
    pub fn lines(&self, parent: u32, nodes: usize, text: (u32, u32), marks: (u32, u32)) -> Option<Lines> {
        if text.0 == text.1 && self.nodes.len() == nodes {
            return Some(Lines { text, depth: 0, span: Span(0, 0), marks });
        }
        let node = self.nodes[parent as usize].last;
        let n = self.nodes.get(node as usize)?;
        // In a node that was there before, a separator comes first.
        let new = self.nodes.len() - nodes;
        let from = if new == 0 { text.0 + 1 } else { text.0 };
        let alone = n.kind == Kind::Text && n.b == text.1 && (new == 0 || new == 1 && node as usize == nodes);
        alone.then_some(Lines { text: (from, text.1), depth: n.depth, span: n.span, marks })
    }

    /// Prints declarations below `parent` that were printed elsewhere.
    pub fn repeat_lines(&mut self, parent: u32, lines: Lines) {
        let Lines { text, depth, span, marks } = lines;
        let node = self.open_text(parent, span);
        let place = self.write_again(text, depth, self.nodes[node as usize].depth);
        if let Some(map) = &mut self.map {
            for i in marks.0..marks.1 {
                let mark = map.marks[i as usize];
                let (line, at) = place(mark.at);
                map.marks.push(Mark { at: if mark.source == GOES_ON { line } else { at }, ..mark });
            }
            map.nodes[node as usize][1] += marks.1 - marks.0;
        }
        let n = &mut self.nodes[node as usize];
        (n.span, n.b) = (span, self.text.len() as u32);
    }

    /// The node that declarations in `parent` go to, which is a fresh copy
    /// if anything was placed after it, even something that prints nothing.
    pub fn leaf_parent(&mut self, parent: u32) -> u32 {
        if self.nodes[parent as usize].next != NONE { self.copy(parent) } else { parent }
    }

    /// A node below `parent` for a declaration: the text node before it if
    /// nothing was written since.
    #[inline(always)]
    fn open_text(&mut self, parent: u32, span: Span) -> u32 {
        let last = self.nodes[parent as usize].last;
        let here = self.text.len() as u32;
        let open = |n: &Node| n.kind == Kind::Text && n.b == here;
        let node = if last != NONE && open(&self.nodes[last as usize]) {
            last
        } else {
            let node = self.add(parent, Kind::Text, here, here, span);
            if self.watched {
                self.first.push((node, span));
            }
            if let Some(map) = &mut self.map {
                map.nodes[node as usize] = [map.marks.len() as u32; 2];
            }
            node
        };
        let n = &self.nodes[node as usize];
        if n.a != n.b {
            self.text.push(if self.short { ';' } else { '\n' });
        }
        node
    }

    /// Prints a declaration below `parent`.
    pub fn declaration(&mut self, parent: u32, name: [&str; 2], colon: &str, value: &str, span: Span) {
        let node = self.open_text(parent, span);
        let n = &mut self.nodes[node as usize];
        n.span = span;
        let out = &mut self.text;
        indent(out, n.depth as usize);
        let name_at = out.len() as u32;
        put(out, name[0]);
        put(out, name[1]);
        put(out, if self.short { ":" } else { colon });
        if let Some(map) = &mut self.map {
            let [name, value] = map.next;
            map.marks.push(Mark { at: name_at, source: name });
            map.marks.push(Mark { at: out.len() as u32, source: value });
            map.nodes[node as usize][1] += 2;
        }
        // Only custom properties have more lines, without the indentation.
        let mut rest = value;
        if colon.len() == 1 {
            rest = &value[..find_byte(b'\n', value.as_bytes())];
        }
        put(out, rest);
        while rest.len() < value.len() {
            let line = value[rest.len() + 1..].split('\n').next().unwrap_or("");
            rest = &value[..rest.len() + 1 + line.len()];
            out.push('\n');
            if !line.is_empty() {
                if let Some(map) = &mut self.map {
                    map.marks.push(Mark { at: out.len() as u32, source: GOES_ON });
                    map.nodes[node as usize][1] += 1;
                }
                indent(out, n.depth as usize);
                out.push_str(line);
            }
        }
        if !self.short {
            out.push(';');
        }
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
        put(out, lines.next().unwrap());
        let rest: Vec<&str> = lines.collect();
        let blank = |l: &str| l.bytes().all(|b| b == b' ' || b == b'\t');
        let spaces = |l: &&str| l.bytes().take_while(|b| matches!(b, b' ' | b'\t')).count();
        let min = rest.iter().filter(|l| !blank(l)).map(spaces).min();
        let min = min.unwrap_or(0).min(column);
        for line in rest {
            out.push('\n');
            if !blank(line) {
                indent(out, depth);
                out.push_str(&line[min..]);
            }
        }
        n.b = out.len() as u32;
        node
    }
}

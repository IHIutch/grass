//! What each statement at the top level of a file printed, so that the next
//! compile can keep it or put something else in its place.

use super::extend::Steps;
use super::modules::ModuleGraph;
use super::out::{Kind, ROOT};
use super::{Place, Sheet};
use crate::values::*;
use std::ops::Range;

/// Nodes and `@extend`s that belong together, both in the order they were made.
#[derive(Clone, Default)]
pub struct Piece {
    pub nodes: Range<u32>,
    pub extends: Range<u32>,
}

/// What one statement printed.
#[derive(Default)]
pub struct Printed {
    piece: Piece,
    /// The first and the last of the nodes that are in no block, or NONE.
    chain: (u32, u32),
    /// All of them if one is a comment or an `@import`, whose place depends on
    /// what else there is.
    loose: Vec<u32>,
}

/// Where the sheet is before a statement runs.
pub struct Before {
    last: u32,
    late: usize,
}

impl Sheet {
    /// Before the program runs again.
    pub fn start_over(&mut self) {
        // Goes back to before the end of the last compile.
        for (node, sel) in std::mem::take(&mut self.changed) {
            self.out.nodes[node as usize].a = sel;
        }
        self.pieces = Some(Vec::new());
        (self.at, self.plain, self.looked, self.prints) = (Place::at(ROOT), false, false, 0);
        // An error may have left a statement half done.
        self.since = (self.out.nodes.len() as u32, self.extends.len());
        self.sels.adjacent.clear();
        self.outside.clear();
        self.out.take_children(ROOT);
        self.modules.start_over(self.out.nodes.len() as u32);
    }

    /// How much memory the output takes, with that of earlier compiles.
    pub fn size(&self) -> usize {
        size_of_val(&self.out.nodes[..]) + self.out.text.len()
    }

    /// Starts another piece, in a compile that others may follow.
    pub fn start_piece(&mut self) -> Before {
        self.since = (self.out.nodes.len() as u32, self.extends.len());
        Before { last: self.out.last_child(self.modules.root()), late: self.modules.late().len() }
    }

    fn piece(&self) -> Piece {
        Piece { nodes: self.since.0..self.out.nodes.len() as u32, extends: self.since.1..self.extends.len() }
    }

    fn add_piece(&mut self, piece: Piece) {
        let Some(pieces) = &mut self.pieces else { return };
        match pieces.last_mut() {
            // Both go on where the last one ended.
            Some(last) if (last.nodes.end, last.extends.end) == (piece.nodes.start, piece.extends.start) => {
                (last.nodes.end, last.extends.end) = (piece.nodes.end, piece.extends.end);
            }
            _ => pieces.push(piece),
        }
    }

    /// Ends the piece of a statement and returns that.
    pub fn printed_since(&mut self, before: &Before) -> Printed {
        let piece = self.piece();
        self.since = (piece.nodes.end, piece.extends.end);
        self.add_piece(piece.clone());
        let root = self.modules.root();
        let late = &self.modules.late()[before.late..];
        let mut printed = Printed { piece, chain: (NONE, NONE), loose: Vec::new() };
        let end = self.out.last_child(root);
        if end != before.last {
            let first = match before.last {
                NONE => self.out.nodes[root as usize].first,
                last => self.out.nodes[last as usize].next,
            };
            printed.chain = (first, end);
        }
        let next = |&at: &u32| Some(self.out.nodes[at as usize].next).filter(|&next| next != NONE);
        let all = || std::iter::successors(Some(printed.chain.0).filter(|&first| first != NONE), next);
        if !late.is_empty() || all().any(|n| matches!(self.out.nodes[n as usize].kind, Kind::Comment | Kind::Import)) {
            printed.loose = all().chain(late.iter().copied()).collect();
            printed.loose.sort_unstable();
        }
        printed
    }

    /// Puts what a statement printed in an earlier compile where the running
    /// module prints now.
    pub fn keep(&mut self, printed: &Printed) {
        let root = self.modules.root();
        let Printed { piece, chain, loose } = printed;
        if !piece.extends.is_empty() {
            self.modules.extends();
        }
        self.add_piece(piece.clone());
        for &node in loose.iter().chain([&chain.1]).filter(|&&node| node != NONE) {
            self.out.nodes[node as usize].next = NONE;
        }
        if loose.is_empty() && chain.0 != NONE {
            self.out.append_all(root, *chain);
        }
        for &node in loose {
            match self.out.nodes[node as usize].kind {
                Kind::Import => self.place_import(root, node),
                kind => {
                    let before = self.out.last_child(root);
                    self.out.append_all(root, (node, node));
                    if kind == Kind::Comment {
                        self.modules.comment(node, before);
                    }
                }
            }
        }
    }

    /// Puts an `@import` that has no place yet into the root.
    pub(super) fn place_import(&mut self, root: u32, node: u32) {
        let here = self.modules.takes_import(self.out.last_child(root));
        if here {
            self.out.append_all(root, (node, node));
        }
        self.modules.import(node, !here);
    }

    /// See `Extends::steps`. Nodes and `@extend`s of earlier compiles that did
    /// not come again don't count.
    pub(super) fn steps(&self, graph: &ModuleGraph) -> Steps {
        let pieces: Vec<Piece> = self.pieces.iter().flatten().cloned().chain([self.piece()]).collect();
        self.extends.steps(&self.sels, &self.out, &pieces, graph)
    }
}

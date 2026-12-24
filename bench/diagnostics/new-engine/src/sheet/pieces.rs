//! What each statement at the top level of a file printed, so that the next
//! compile can keep it or put something else in its place.

use super::out::Kind;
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
#[derive(Clone, Default)]
pub struct Printed {
    pub piece: Piece,
    /// The first and the last of the nodes that are in no block, or NONE.
    pub chain: (u32, u32),
    /// Whether one of these is a comment or an `@import`, whose place depends on
    /// what else there is.
    pub loose: bool,
}

/// Where the sheet is before a statement runs.
pub struct Before {
    nodes: u32,
    extends: u32,
    root: u32,
    last: u32,
}

/// The nodes of a root that is being put together.
pub struct Chain {
    root: u32,
    last: u32,
}

impl Sheet {
    pub fn before(&self) -> Before {
        let root = self.modules.root();
        Before {
            nodes: self.out.nodes.len() as u32,
            extends: self.extends.len(),
            root,
            last: self.out.last_child(root),
        }
    }

    pub fn printed_since(&self, before: Before) -> Printed {
        let Before { nodes, extends, root, last } = before;
        let piece = Piece { nodes: nodes..self.out.nodes.len() as u32, extends: extends..self.extends.len() };
        let end = self.out.last_child(root);
        if end == last {
            return Printed { piece, chain: (NONE, NONE), loose: self.modules.has_late() };
        }
        let first = match last {
            NONE => self.out.nodes[root as usize].first,
            _ => self.out.nodes[last as usize].next,
        };
        let mut loose = self.modules.has_late();
        let mut at = first;
        while at != NONE {
            let n = &self.out.nodes[at as usize];
            loose |= matches!(n.kind, Kind::Comment | Kind::Import);
            at = n.next;
        }
        Printed { piece, chain: (first, end), loose }
    }

    /// The module that is running and its root.
    pub fn here(&self) -> (u32, u32) {
        (self.modules.now(), self.modules.root())
    }

    /// Goes to a new root for a statement of a module that runs again.
    pub fn run_again_in(&mut self, module: u32) {
        let root = self.out.root();
        self.modules.go_to(module, root);
        self.at = Place::at(root);
    }

    /// Goes back to before the end of the last compile.
    pub fn reopen(&mut self) {
        for (node, sel) in std::mem::take(&mut self.changed) {
            self.out.nodes[node as usize].a = sel;
        }
    }

    pub fn start_chain(&mut self, root: u32) -> Chain {
        Chain { root, last: NONE }
    }

    /// Whether the running module or file has printed nothing yet.
    pub fn is_empty_root(&self) -> bool {
        self.out.nodes[self.modules.root() as usize].first == NONE
    }

    pub fn link(&mut self, chain: &mut Chain, printed: &Printed) {
        let (first, last) = printed.chain;
        if first == NONE {
            return;
        }
        match chain.last {
            NONE => self.out.nodes[chain.root as usize].first = first,
            before => self.out.nodes[before as usize].next = first,
        }
        chain.last = last;
    }

    /// Returns whether the root has anything.
    pub fn end_chain(&mut self, chain: Chain) -> bool {
        match chain.last {
            NONE => self.out.nodes[chain.root as usize].first = NONE,
            last => self.out.nodes[last as usize].next = NONE,
        }
        self.out.nodes[chain.root as usize].last = chain.last;
        chain.last != NONE
    }

    /// Whether anything happened that the next compile could not repeat.
    pub fn entangled(&self) -> Option<&'static str> {
        if !self.out.invalid.is_empty() {
            return Some("a declaration without a valid value");
        }
        self.modules.has_imports().then_some("an @import of CSS at the top level")
    }

    /// The nodes and `@extend`s that count now, in the order of the program.
    pub fn set_pieces(&mut self, pieces: Vec<Piece>) {
        self.modules.back_to_start();
        self.pieces = pieces;
    }
}

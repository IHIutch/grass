//! `@at-root`: which of the blocks around it stay around what is printed in
//! it.

use super::out::{Kind, Out};
use super::sel::{Allow, P};
use super::{Place, Sheet};
use crate::values::*;

/// `(with: a b)` or `(without: a b)`.
struct Query {
    with: bool,
    /// In lower case: at-rules, `rule` for style rules and `all`.
    names: Vec<String>,
}

impl Query {
    fn parse(text: &str) -> R<Query> {
        let mut p = P::new(text, Allow { parents: false, plain: false });
        // The parser put the first bracket there.
        p.at = 1;
        p.space();
        let with = p.scan_word("with");
        if !with && !p.scan_word("without") {
            // Dart Sass leaves out the period after a word that goes on.
            let goes_on = text[p.at..].get(..7).is_some_and(|word| word.eq_ignore_ascii_case("without"));
            return p.err(&format!("Expected \"with\" or \"without\"{}", if goes_on { "" } else { "." }));
        }
        p.space();
        p.expect(b':')?;
        p.space();
        let mut names = Vec::new();
        while names.is_empty() || p.starts_ident() {
            names.push(p.ident_text()?.to_ascii_lowercase());
            p.space();
        }
        p.expect(b')')?;
        if p.at < text.len() {
            return p.err("expected no more input.");
        }
        Ok(Query { with, names })
    }

    /// Whether the query leaves out the at-rules of this name.
    fn leaves_out(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name || n == "all") != self.with
    }

    fn leaves_out_node(&self, v: &Values, out: &Out, node: u32) -> bool {
        let n = &out.nodes[node as usize];
        match n.kind {
            Kind::Rule => self.leaves_out("rule"),
            Kind::Media => self.leaves_out("media"),
            Kind::Supports => self.leaves_out("supports"),
            Kind::At => {
                let name = v.text(n.a)[1..].split_ascii_whitespace().next().unwrap_or("");
                self.leaves_out(&name.to_ascii_lowercase())
            }
            // Only `all` means the steps of an animation.
            _ => self.names.iter().any(|n| n == "all") && !self.with,
        }
    }
}

impl Sheet {
    /// Leaves the blocks that a query names, or all rules without one. If that
    /// changes nothing it reports false, and there is no block to close.
    pub fn open_root(&mut self, v: &Values, query: Option<u32>) -> R<bool> {
        let query = match query {
            Some(text) => Query::parse(v.text(text))?,
            None => Query { with: false, names: vec!["rule".to_owned()] },
        };
        // The blocks to keep, innermost first, and how many of them are inside
        // one that goes. Those further out can stay as they are.
        let (mut kept, mut inside) = (Vec::new(), 0);
        let mut at = self.at.parent;
        let root = self.modules.root();
        while at != root {
            if query.leaves_out_node(v, &self.out, at) {
                inside = kept.len();
            } else {
                kept.push(at);
            }
            at = self.out.nodes[at as usize].parent;
        }
        let home = kept.get(inside).copied().unwrap_or(root);
        if home == self.at.parent {
            return Ok(false);
        }
        kept.truncate(inside);
        let parent = kept.iter().rev().fold(home, |parent, &node| self.out.copy_into(parent, node));
        let mut inside = Place { parent, ..self.at };
        if query.leaves_out("rule") {
            // This hides the rule from what is printed, but not from `&`.
            (inside.rule, inside.rule_node) = (NONE, NONE);
        }
        if query.leaves_out("media") {
            inside.media = None;
        }
        inside.in_keyframes &= !query.leaves_out("keyframes");
        // Sass forgets about a block that can stay as it is.
        inside.in_at_rule &= kept.iter().any(|&node| self.out.nodes[node as usize].kind == Kind::At);
        self.enter(inside);
        Ok(true)
    }
}

//! `@at-root`: which of the blocks around it stay around what is printed in
//! it.

use super::out::{Kind, Out, ROOT};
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
        if text.contains(['\\', '/']) {
            return unsupported("escapes and comments in an @at-root query");
        }
        let bad = || error(format!("This is not a query for @at-root: {text}"));
        let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) else { return bad() };
        let Some((word, names)) = inner.split_once(':') else { return bad() };
        let word = word.trim_ascii().to_ascii_lowercase();
        let names: Vec<_> = names.split_ascii_whitespace().map(str::to_ascii_lowercase).collect();
        if !matches!(&word[..], "with" | "without") || names.is_empty() || !names.iter().all(|n| is_identifier(n)) {
            return bad();
        }
        Ok(Query { with: word == "with", names })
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

fn is_identifier(name: &str) -> bool {
    let start = name.strip_prefix('-').unwrap_or(name);
    let letter = |c: char| c == '_' || c.is_ascii_alphabetic() || !c.is_ascii();
    (start.starts_with(letter) || name.starts_with("--"))
        && name.chars().all(|c| letter(c) || c == '-' || c.is_ascii_digit())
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
        while at != ROOT {
            if query.leaves_out_node(v, &self.out, at) {
                inside = kept.len();
            } else {
                kept.push(at);
            }
            at = self.out.nodes[at as usize].parent;
        }
        let home = kept.get(inside).copied().unwrap_or(ROOT);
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

//! The stylesheet being built. It knows text, but not the program: whoever
//! runs that says which block opens and closes, and what is printed in it.
//!
//! `sel` and `media` are the selectors and queries, `out` the tree of what was
//! printed and `modules` who printed it. `extend` changes the tree at the
//! end, and `print` turns it into CSS. This file puts the pieces together.

mod extend;
mod media;
mod modules;
mod out;
mod print;
mod sel;

use crate::values::*;
use extend::{Extends, Site};
use media::{Media, MediaTable};
use modules::Modules;
use out::{Kind, Out, ROOT};
use sel::Sels;

/// Where in the stylesheet the program is.
#[derive(Clone, Copy)]
struct Place {
    /// Node that receives children.
    parent: u32,
    /// Selector of the current style rule, or NONE.
    rule: u32,
    /// Node of the current rule; copies of it name this one.
    rule_node: u32,
    /// The rule's selector ignoring `@at-root`.
    outer_rule: u32,
    media: Option<Media>,
    in_keyframes: bool,
    in_at_rule: bool,
}

pub struct Sheet {
    sels: Sels,
    media: MediaTable,
    out: Out,
    extends: Extends,
    modules: Modules,
    at: Place,
    /// Where the blocks around it are, outermost first.
    outside: Vec<Place>,
}

impl Sheet {
    pub fn new() -> Self {
        Sheet {
            sels: Sels::new(),
            media: MediaTable::default(),
            out: Out::new(),
            extends: Extends::default(),
            modules: Modules::new(),
            at: Place {
                parent: ROOT,
                rule: NONE,
                rule_node: NONE,
                outer_rule: NONE,
                media: None,
                in_keyframes: false,
                in_at_rule: false,
            },
            outside: Vec::with_capacity(16),
        }
    }

    /// The finished CSS.
    pub fn finish(&mut self, v: &mut Values) -> R<String> {
        if !self.extends.is_empty() {
            self.extends.run(v, &mut self.sels, &mut self.out, &self.modules.graph())?;
        }
        print::print(v, &self.sels, &self.out)
    }

    // ---- blocks ---------------------------------------------------------
    //
    // Everything is printed in the block opened last, until `close`.

    /// Opens a style rule with this selector text.
    pub fn open_rule(&mut self, v: &mut Values, text: u32) -> R<()> {
        let parsed = self.sels.parse_selector(v, text)?;
        let implicit = self.at.rule != NONE || self.at.outer_rule == NONE;
        let rule = self.sels.resolve_selector(v, parsed, self.at.outer_rule, implicit)?;
        let node = self.add_block(Kind::Rule, rule, NONE, None)?;
        self.enter(Place { parent: node, rule, rule_node: node, outer_rule: rule, ..self.at });
        Ok(())
    }

    /// Closes a style rule. An empty line follows the outermost ones.
    pub fn close_rule(&mut self) {
        self.close();
        if self.at.rule == NONE {
            let last = self.out.last_child(self.at.parent);
            if last != NONE {
                self.out.nodes[last as usize].group_end = true;
            }
        }
    }

    /// Closes any other block.
    pub fn close(&mut self) {
        self.at = self.outside.pop().expect("a block is open");
    }

    fn enter(&mut self, inside: Place) {
        self.outside.push(std::mem::replace(&mut self.at, inside));
    }

    /// Whether blocks without a name are steps of an animation.
    pub fn in_keyframes(&self) -> bool {
        self.at.in_keyframes
    }

    /// Opens `from`, `to` or `50%` inside `@keyframes`.
    pub fn open_keyframe(&mut self, v: &mut Values, text: u32) -> R<()> {
        if self.out.nodes[self.at.parent as usize].kind == Kind::Keyframe {
            return error("Style rules may not be used within keyframe blocks.");
        }
        let mut names = Vec::new();
        for part in v.text(text).split(',') {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            if lower == "from" || lower == "to" {
                names.push(lower);
            } else if let Some(n) = part.strip_suffix('%') {
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    return unsupported(format!("the keyframe selector {part}"));
                }
                names.push(part.to_owned());
            } else {
                return error("Expected \"to\" or \"from\".");
            }
        }
        let text = v.intern(&names.join(", "));
        let node = self.add_block(Kind::Keyframe, text, 0, None)?;
        self.enter(Place { parent: node, ..self.at });
        Ok(())
    }

    /// Opens `@media`. Reports whether its queries can match inside those
    /// around it; if not, there is no block.
    pub fn open_media(&mut self, v: &mut Values, query: u32) -> R<bool> {
        let Some(media) = self.media.nested(v, query, self.at.media)? else { return Ok(false) };
        let text = self.media.text(media.list);
        let node = self.add_block(Kind::Media, text, media.list, Some(media))?;
        self.enter_below_rule(node);
        self.at.media = Some(media);
        Ok(true)
    }

    pub fn open_supports(&mut self, text: u32) -> R<()> {
        let node = self.add_block(Kind::Supports, text, 0, None)?;
        self.enter_below_rule(node);
        Ok(())
    }

    /// Opens another at-rule. `name` is without the `@`, `text` is everything
    /// before the block.
    pub fn open_at_rule(&mut self, name: &str, text: u32) -> R<()> {
        let keyframes = unvendor(name) == "keyframes";
        let bare = keyframes || self.at.in_keyframes || name == "font-face";
        let node = self.add_block(Kind::At, text, 0, None)?;
        if bare {
            self.enter(Place { parent: node, ..self.at });
        } else {
            self.enter_below_rule(node);
        }
        if keyframes {
            self.at.in_keyframes = true;
        } else {
            self.at.in_at_rule = true;
        }
        Ok(())
    }

    /// Leaves all rules, for `@at-root`.
    pub fn open_root(&mut self) -> R<()> {
        let mut at = self.at.parent;
        while at != ROOT {
            let n = &self.out.nodes[at as usize];
            if n.kind != Kind::Rule {
                return unsupported("@at-root inside an at-rule");
            }
            at = n.parent;
        }
        self.enter(Place { parent: ROOT, rule: NONE, rule_node: NONE, ..self.at });
        Ok(())
    }

    /// Goes into `node`, where a copy of the current rule goes around what is
    /// printed.
    fn enter_below_rule(&mut self, node: u32) {
        let mut parent = node;
        if self.at.rule != NONE {
            parent = self.out.add(node, Kind::Rule, self.at.rule, self.at.rule_node);
        }
        self.enter(Place { parent, ..self.at });
    }

    /// Adds a block, first climbing out of nodes that it cannot nest in: rules,
    /// and `@media` that `media` was merged from.
    fn add_block(&mut self, kind: Kind, a: u32, b: u32, media: Option<Media>) -> R<u32> {
        let mut parent = self.at.parent;
        while parent != ROOT {
            let n = &self.out.nodes[parent as usize];
            let through = match n.kind {
                Kind::Rule => true,
                Kind::Media => media.is_some_and(|m| self.media.merged_from(m, n.b)),
                _ => false,
            };
            if !through {
                break;
            }
            parent = n.parent;
        }
        if parent != ROOT && self.has_following(parent)? {
            let p = self.out.nodes[parent as usize];
            let last = self.out.last_child(p.parent);
            let l = &self.out.nodes[last as usize];
            parent = if l.kind == Kind::Media && p.kind == Kind::Media && l.a == p.a {
                last
            } else {
                self.out.copy(parent)
            };
        }
        Ok(self.out.add(parent, kind, a, b))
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

    // ---- what blocks hold -----------------------------------------------

    /// Whether declarations may stand here.
    pub fn takes_declarations(&self) -> bool {
        self.at.rule != NONE || self.at.in_at_rule || self.at.in_keyframes
    }

    /// Prints a declaration. Its name comes in two parts.
    pub fn declaration(&mut self, name: [&[u8]; 2], colon: &[u8], value: &[u8]) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        self.out.declaration(self.at.parent, name, colon, value);
    }

    /// Prints an at-rule without a block.
    pub fn statement(&mut self, text: u32) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        self.out.add(self.at.parent, Kind::AtLeaf, text, 0);
    }

    /// Whether a comment printed now is the first thing in its block.
    pub fn at_start(&mut self) -> bool {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        self.out.last_child(self.at.parent) == NONE
    }

    /// Prints a comment that began at `column`. A trailing one stays on the
    /// line of what was printed before.
    pub fn comment(&mut self, text: &str, column: usize, trailing: bool) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        let node = self.out.comment(self.at.parent, text, column, trailing);
        if self.at.parent == ROOT {
            self.modules.comment(node);
        }
    }

    pub fn extend(&mut self, v: &mut Values, text: u32, optional: bool) -> R<()> {
        let node = self.at.rule_node;
        if node == NONE || self.at.rule == NONE {
            return error("@extend may only be used within style rules.");
        }
        let media = self.at.media.map_or(NONE, |m| self.media.text(m.list));
        let site = Site { node, media, module: self.modules.now() };
        self.extends.add(v, &mut self.sels, &self.out, text, optional, site)
    }

    /// The value of `&`.
    pub fn parent_selector(&self, v: &mut Values) -> V {
        // `@at-root` leaves the rule but not its `&`.
        if self.at.outer_rule == NONE {
            return V::Null;
        }
        self.sels.selector_value(v, self.at.outer_rule)
    }

    // ---- modules --------------------------------------------------------

    /// What is printed until `leave_module` belongs to the next module.
    pub fn enter_module(&mut self) {
        self.modules.enter(self.out.nodes.len() as u32);
    }

    pub fn leave_module(&mut self) {
        self.modules.leave(self.out.nodes.len() as u32, self.out.last_child(ROOT));
    }

    /// Notes that the running module uses or forwards `module`.
    pub fn uses(&mut self, module: u32) {
        self.modules.uses(module);
    }

    /// Prints the comments that stand before a module that already ran.
    /// Reports whether there are any.
    pub fn repeat_comments(&mut self, module: u32) -> R<bool> {
        let comments = self.modules.comments_before(module)?;
        for &id in &comments {
            let n = self.out.nodes[id as usize];
            self.out.add(ROOT, n.kind, n.a, n.b);
        }
        Ok(!comments.is_empty())
    }
}

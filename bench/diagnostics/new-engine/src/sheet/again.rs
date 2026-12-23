//! Finished CSS that is printed in another place: what `load-css()` loads and
//! what an `@import` brings along whose file uses modules.

use super::extend::Changed;
use super::modules::{Combined, Part};
use super::out::Kind;
use super::{Place, Sheet};
use crate::values::*;

impl Sheet {
    /// Prints the CSS of a module and of those it uses.
    pub fn print_module(&mut self, v: &mut Values, module: u32) -> R<()> {
        let all = self.modules.combined(&self.out, module);
        self.print_combined(v, all)
    }

    /// Whether that is nothing.
    pub fn is_empty_module(&self, module: u32) -> bool {
        self.modules.combined(&self.out, module).nodes.is_empty()
    }

    /// Prints what an imported file and the modules it uses printed.
    pub fn print_part(&mut self, v: &mut Values, part: Part) -> R<()> {
        let all = self.modules.combined_all(&self.out, &part.used);
        self.print_combined(v, all)?;
        part.nodes.into_iter().try_for_each(|node| self.bring(v, node))
    }

    /// Moves a node of an imported file here.
    fn bring(&mut self, v: &mut Values, node: u32) -> R<()> {
        let n = self.out.nodes[node as usize];
        let parent = match n.kind {
            Kind::Root => unreachable!(),
            Kind::Text | Kind::Comment | Kind::AtLeaf => self.at.parent,
            Kind::Import => {
                let root = self.modules.root();
                if self.at.parent != root {
                    self.at.parent
                } else {
                    let here = self.modules.takes_import(self.out.last_child(root));
                    if here {
                        self.out.move_to(root, node);
                    } else {
                        self.out.set_aside(root, node);
                    }
                    self.modules.import(node, !here);
                    return Ok(());
                }
            }
            // Dart Sass forgets these.
            Kind::Keyframe => return Ok(()),
            Kind::Media => {
                let merged = match self.at.media {
                    Some(outer) => self.media.merges(v, outer, n.b),
                    None => true,
                };
                self.block_parent(|_, _| merged)?
            }
            Kind::Rule | Kind::Supports | Kind::At => self.block_parent(|_, _| false)?,
        };
        self.out.move_to(parent, node);
        Ok(())
    }

    fn print_combined(&mut self, v: &mut Values, all: Combined) -> R<()> {
        let mut changed = Changed::default();
        if all.extends {
            let graph = self.modules.graph(all.users_first);
            changed = self.extends.run(v, &mut self.sels, &self.out, &graph)?;
        }
        all.nodes.into_iter().try_for_each(|node| self.again(v, node, &changed))
    }

    /// Prints a node again. `changed` has the selectors of rules after every
    /// `@extend`.
    fn again(&mut self, v: &mut Values, node: u32, changed: &Changed) -> R<()> {
        let n = self.out.nodes[node as usize];
        if let Some(map) = &mut self.out.map {
            map.next = map.nodes[node as usize];
        }
        match n.kind {
            Kind::Root => unreachable!(),
            Kind::Text | Kind::Comment => {
                self.at.parent = self.out.leaf_parent(self.at.parent);
                let before = self.out.last_child(self.at.parent);
                let id = self.out.repeat(self.at.parent, node);
                if n.kind == Kind::Comment && self.at.parent == self.modules.root() {
                    self.modules.comment(id, before);
                }
                return Ok(());
            }
            Kind::AtLeaf => {
                self.statement(n.a, n.span);
                return Ok(());
            }
            Kind::Import => {
                self.import(n.a, n.span);
                return Ok(());
            }
            Kind::Rule => {
                if self.at.in_keyframes && self.out.nodes[self.at.parent as usize].kind == Kind::Keyframe {
                    return error_at("Style rules may not be used within keyframe blocks.", Marks::at(n.span));
                }
                let first = if n.b == NONE { node } else { n.b };
                let sel = changed.get(&first).copied().unwrap_or(n.a);
                self.open_selector(v, sel, n.span)?;
                self.children_again(v, node, changed)?;
                self.close_rule();
                return Ok(());
            }
            Kind::Media => {
                if !self.open_media(v, n.a, n.span)? {
                    return Ok(());
                }
            }
            Kind::Supports => self.open_supports(n.a, n.span)?,
            Kind::Keyframe => {
                let node = self.add_block(Kind::Keyframe, n.a, 0, None, n.span)?;
                self.enter(Place { parent: node, ..self.at });
            }
            Kind::At => {
                // It left the rules around it when it was printed first.
                let name = v.text(n.a)[1..].split_ascii_whitespace().next().unwrap_or("");
                let keyframes = unvendor(name) == "keyframes";
                let node = self.add_block(Kind::At, n.a, 0, None, n.span)?;
                self.enter(Place { parent: node, ..self.at });
                if keyframes {
                    self.at.in_keyframes = true;
                } else {
                    self.at.in_at_rule = true;
                }
            }
        }
        self.children_again(v, node, changed)?;
        self.close();
        Ok(())
    }

    fn children_again(&mut self, v: &mut Values, node: u32, changed: &Changed) -> R<()> {
        let mut at = self.out.nodes[node as usize].first;
        while at != NONE {
            self.again(v, at, changed)?;
            at = self.out.nodes[at as usize].next;
        }
        Ok(())
    }
}

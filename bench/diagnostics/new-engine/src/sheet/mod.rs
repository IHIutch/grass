//! The stylesheet being built. It knows text, but not the program: whoever
//! runs that says which block opens and closes, and what is printed in it.
//!
//! `sel` and `media` are the selectors and queries, `at_root` says which blocks
//! `@at-root` leaves, `out` is the tree of what was printed, `modules` who
//! printed it and `again` prints a part of it somewhere else. `extend` changes the tree at the end, `print` turns it into CSS
//! and `map` says where that comes from. `functions` are those of
//! `sass:selector`. This file puts the pieces together.

mod again;
mod at_root;
mod extend;
mod functions;
mod map;
mod media;
mod modules;
mod out;
mod pieces;
mod print;
mod sel;

use std::borrow::Cow;

use crate::files::Sources;
use crate::values::builtins::OfSelectors;
use crate::values::deprecated::adjacent_compounds;
use crate::values::*;
use extend::{Changed, Extends, Site};
pub use map::Map;
use media::{Media, MediaTable};
use modules::{Modules, Part};
use out::{Kind, Out, ROOT};
use pieces::Piece;
pub use pieces::Printed;
use print::{Paper, Printer};
use sel::{Allow, Sels};
pub use sel::{Bogus, BogusPart, Born, Written, find_name};

/// Where in the stylesheet the program is.
#[derive(Clone, Copy)]
struct Place {
    /// Node that receives children.
    parent: u32,
    /// Selector of the current style rule, or NONE.
    rule: u32,
    /// Node of the current rule; copies of it name this one.
    rule_node: u32,
    /// The rule's selector ignoring `@at-root`, and its node.
    outer_rule: u32,
    outer_node: u32,
    media: Option<Media>,
    in_keyframes: bool,
    in_at_rule: bool,
    /// Whether the current rule comes from plain CSS.
    plain: bool,
    /// Whether it is nested in another one for the browser to resolve. Then
    /// everything stays where it is.
    nested: bool,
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
    /// Fail at this step.
    pub stop: Option<Step>,
    /// Whether the file that runs is plain CSS.
    pub plain: bool,
    /// What was printed so far, unless that is everything there is, and where
    /// the piece of the running statement starts.
    pieces: Option<Vec<Piece>>,
    since: (u32, u32),
    /// Rules that got another selector at the end, and the one before that.
    changed: Vec<(u32, u32)>,
    /// How often this compile printed finished CSS, the end included.
    prints: usize,
    /// For each time and for the end what the last replay of `@extend` went by,
    /// and the new selector that each of its rules got, if any.
    replayed: Vec<(Vec<u32>, Vec<Option<u32>>)>,
    /// What each node at the root was printed as in a module, the time with this
    /// number, and a hash of the selectors that its rules got from `@extend`s.
    printed: Table<(u32, usize, u32), (u64, Printed)>,
    paper: Paper,
    /// Whether something looked at what other statements printed or extended.
    pub looked: bool,
}

impl Sheet {
    pub fn new(maps: bool, short: bool) -> Self {
        Sheet {
            sels: Sels::new(),
            media: MediaTable::default(),
            out: Out::new(maps, short),
            extends: Extends::default(),
            modules: Modules::new(),
            at: Place::at(ROOT),
            outside: Vec::with_capacity(16),
            stop: None,
            plain: false,
            pieces: None,
            since: (0, 0),
            changed: Vec::new(),
            prints: 0,
            replayed: Vec::new(),
            printed: Table::default(),
            paper: Paper::default(),
            looked: false,
        }
    }

    /// Where a step is, and the block of the `@media` around it. A rule starts
    /// at its `{` here.
    pub fn place_of(&self, step: Step) -> (Span, Option<Span>) {
        match step {
            Step::Extend(i) => self.extends.place(i),
            Step::Rule(node) => (self.out.nodes[node as usize].span, self.out.media(node).map(|n| n.span)),
        }
    }

    /// What an `@extend` extends.
    pub fn target<'a>(&self, v: &Values<'a>, extend: u32) -> &'a str {
        self.extends.target(v, &self.sels, extend)
    }

    /// Whether to say where things come from.
    pub fn maps(&self) -> bool {
        self.out.map.is_some()
    }

    /// Says it for what is printed or opened next, and for its value.
    pub fn comes_from(&mut self, whole: u32, value: u32) {
        if let Some(map) = &mut self.out.map {
            map.next = [whole, value];
        }
    }

    /// The finished CSS, and its map if there is one.
    pub fn finish(&mut self, v: &mut Values, sources: &Sources) -> R<(String, Option<Map>)> {
        self.modules.end(&mut self.out);
        let mut all = self.modules.combined(&self.out, 0);
        if !self.extends.is_empty() {
            self.prints += 1;
            let changed = self.replay(v, std::mem::take(&mut all.users_first))?;
            self.changed = self.out.change(&changed);
        }
        let printer = Printer::new(v, &self.sels, &self.media, &self.out, sources);
        if self.pieces.is_none() {
            return printer.print(&all.nodes, None);
        }
        let changed: Changed = self.changed.iter().map(|&(n, _)| (n, self.out.nodes[n as usize].a)).collect();
        let before = &self.paper.changed;
        let new = changed.iter().filter(|(rule, sel)| before.get(rule) != Some(sel)).map(|(rule, _)| rule);
        let old = before.keys().filter(|rule| !changed.contains_key(rule));
        let other = new.chain(old).map(|&rule| (self.out.outermost(rule), ())).collect();
        let done = printer.print(&all.nodes, Some((&mut self.paper, other)))?;
        self.paper.changed = changed;
        Ok(done)
    }

    /// The new selectors that the `@extend`s of some modules give to their rules.
    fn replay(&mut self, v: &mut Values, users_first: Vec<usize>) -> R<Changed> {
        let graph = self.modules.graph(users_first);
        let steps = self.steps(&graph);
        if self.pieces.is_none() {
            return Ok(self.extends.run(v, &mut self.sels, &self.out, steps, &graph, NONE)?.0);
        }
        let rules: Vec<u32> = steps.rules().collect();
        let key = self.extends.describe(&self.out, &steps, &graph);
        if self.replayed.len() <= self.prints {
            self.replayed.resize(self.prints + 1, Default::default());
        }
        let last = &mut self.replayed[self.prints];
        if key != last.0 {
            let mut changed = self.extends.run(v, &mut self.sels, &self.out, steps, &graph, NONE)?.0;
            *last = (key, rules.iter().map(|rule| changed.remove(rule)).collect());
        }
        Ok(rules.iter().zip(&last.1).filter_map(|(&rule, new)| Some((rule, (*new)?))).collect())
    }

    // ---- blocks ---------------------------------------------------------
    //
    // Everything is printed in the block opened last, until `close`.

    /// Opens a style rule with this selector text.
    pub fn open_rule(&mut self, v: &mut Values, text: u32, span: Span) -> R<()> {
        let plain = self.plain;
        let parsed = self.sels.parse_with(v, text, Allow { parents: true, plain })?;
        if plain && !self.nests(parsed, plain) {
            let leads = |c: &sel::Complex| self.sels.tokens_of(*c)[0] >= sel::COMB;
            if let Some(i) = self.sels.complexes_of(parsed).iter().position(leads) {
                let at = self.sels.places(v, text, plain)?[i].whole.0;
                return error_in(
                    v.text(text),
                    at,
                    at + 1,
                    "Top-level leading combinators aren't allowed in plain CSS.",
                );
            }
        }
        if self.at.outer_rule == NONE && !plain && self.sels.list_has_parent(parsed) {
            self.sels.stands_alone(v, parsed, v.text(text), None)?;
        }
        self.open_selector(v, parsed, span, plain)
    }

    /// Takes the places in the selector read last where white space is missing,
    /// each with a text that has it.
    pub fn take_adjacent(&mut self) -> Vec<(String, (usize, usize))> {
        std::mem::take(&mut self.sels.adjacent)
    }

    /// Whether a rule stays in the one around it.
    fn nests(&self, parsed: u32, plain: bool) -> bool {
        self.at.rule != NONE && (self.at.plain || plain && self.sels.list_has_parent(parsed))
    }

    /// The same for a selector that was read before.
    #[inline(always)]
    fn open_selector(&mut self, v: &mut Values, parsed: u32, span: Span, plain: bool) -> R<()> {
        let nested = self.nests(parsed, plain);
        let mut rule = parsed;
        let node = if nested || plain && self.sels.list_has_parent(parsed) {
            let nested = std::mem::replace(&mut self.at.nested, nested);
            let node = self.add_block(v, Kind::Rule, rule, NONE, None, span)?;
            self.at.nested = nested;
            node
        } else {
            let implicit = self.at.rule != NONE;
            rule = self.sels.resolve(v, parsed, self.at.outer_rule, implicit)?;
            let node = self.add_block(v, Kind::Rule, rule, NONE, None, span)?;
            if self.at.outer_rule != NONE {
                self.extends.nested(node, parsed, self.at.outer_node, implicit);
            }
            node
        };
        if plain {
            self.out.plain.push(node);
        }
        let place = Place { parent: node, rule, rule_node: node, outer_rule: rule, outer_node: node, ..self.at };
        self.enter(Place { plain, nested, ..place });
        if self.stop == Some(Step::Rule(node)) { error("") } else { Ok(()) }
    }

    /// The node of the rule being printed. None if its combinators are fine.
    pub fn bogus_rule(&self) -> Option<u32> {
        let rule = self.at.rule;
        (rule != NONE && self.sels.bogus(rule) != Bogus::No).then_some(self.at.rule_node)
    }

    /// Whether an `@extend` may have put such combinators into rules.
    pub fn bogus_extender(&self) -> bool {
        self.extends.bogus
    }

    /// The parts of its selector that have combinators in wrong places, after
    /// every `@extend` so far. Nothing if the rule would not be printed anyway.
    pub fn bogus_parts(&mut self, v: &mut Values, rule: u32) -> R<Vec<BogusPart>> {
        self.looked = true;
        let graph = self.modules.so_far();
        let steps = self.steps(&graph);
        let (changed, mut born) = self.extends.run(v, &mut self.sels, &self.out, steps, &graph, rule)?;
        let sel = self.out.selector(rule, &changed);
        if born.is_empty() {
            born = self.extends.born(v, &mut self.sels, &self.out, rule)?;
        }
        let mut parts = self.sels.bogus_parts(v, sel, &born);
        parts.retain(|p| !self.plain || p.kind != Bogus::Leading);
        Ok(parts)
    }

    /// Where the first thing in a rule comes from, or None if it has nothing,
    /// and whether it holds nothing but comments.
    pub fn first_in(&self, rule: u32) -> Option<(Span, bool)> {
        let first = self.out.children(rule).next()?;
        let known = self.out.first.iter().find(|f| f.0 == first);
        let span = known.map_or(self.out.nodes[first as usize].span, |f| f.1);
        let comment = |n: u32| self.out.nodes[n as usize].kind == Kind::Comment;
        Some((span, self.out.children(rule).all(comment)))
    }

    /// The same for an `@extend` in the rule, whether that is printed or not.
    pub fn bogus_extenders(&mut self, v: &mut Values, rule: u32) -> R<Vec<BogusPart>> {
        let born = self.extends.born(v, &mut self.sels, &self.out, rule)?;
        Ok(self.sels.bogus_parts(v, self.out.nodes[rule as usize].a, &born))
    }

    /// The node of the rule that `&` stands for.
    pub fn parent_node(&self) -> u32 {
        self.at.outer_node
    }

    /// The node of the rule being printed.
    pub fn rule_node(&self) -> u32 {
        self.at.rule_node
    }

    /// From now on `first_in` has to know.
    pub fn watch(&mut self) {
        self.out.watched = true;
    }

    /// Where the parts of the text of a selector that was read are.
    pub fn selector_places(&mut self, v: &mut Values, text: u32) -> Vec<sel::Spots> {
        self.sels.places(v, text, self.plain).unwrap_or_default()
    }

    /// For each part of the selector of a rule, the part that was written for
    /// it: of the rule itself, or of the other one that this returns.
    pub fn written_parts(&self, rule: u32) -> (Option<u32>, Vec<Written>) {
        let count = |sel| self.sels.complexes_of(sel).len();
        match self.extends.around(rule) {
            Some((selector, parent, implicit)) => {
                let parents = count(self.out.nodes[parent as usize].a);
                (Some(parent), self.sels.written_parts(selector, parents, implicit))
            }
            None => (None, (0..count(self.out.nodes[rule as usize].a)).map(Written::Own).collect()),
        }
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
    pub fn open_keyframe(&mut self, v: &mut Values, text: u32, span: Span) -> R<()> {
        if self.out.nodes[self.at.parent as usize].kind == Kind::Keyframe {
            return error("Style rules may not be used within keyframe blocks.");
        }
        let mut names = Vec::new();
        let whole = &without_comments(v.text(text));
        for part in whole.split(',') {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            let word = part.trim_start_matches('-').bytes().next().is_some_and(is_name_start);
            let wrong = match &lower[..] {
                "from" | "to" => None,
                _ if word => Some((0, "Expected \"to\" or \"from\".")),
                _ => wrong_percentage(part.as_bytes()),
            };
            if let Some((at, message)) = wrong {
                let at = part.as_ptr() as usize - whole.as_ptr() as usize + at;
                return error_in(whole, at, at, message);
            }
            names.push(lower);
        }
        let text = v.intern(&names.join(", "));
        let node = self.add_block(v, Kind::Keyframe, text, 0, None, span)?;
        self.enter(Place { parent: node, ..self.at });
        Ok(())
    }

    /// Opens `@media`. Reports whether its queries can match inside those
    /// around it; if not, there is no block.
    pub fn open_media(&mut self, v: &mut Values, query: u32, span: Span) -> R<bool> {
        let around = self.at.media.filter(|_| !self.at.nested);
        let Some(media) = self.media.nested(v, query, around, span)? else { return Ok(false) };
        let text = self.media.text(media.list);
        let node = self.add_block(v, Kind::Media, text, media.list, Some(media), media.block)?;
        self.enter_below_rule(node);
        self.at.media = Some(media);
        Ok(true)
    }

    pub fn open_supports(&mut self, v: &mut Values, text: u32, span: Span) -> R<()> {
        let node = self.add_block(v, Kind::Supports, text, 0, None, span)?;
        self.enter_below_rule(node);
        Ok(())
    }

    /// Opens another at-rule. `name` is without the `@`, `text` is everything
    /// before the block.
    pub fn open_at_rule(&mut self, v: &mut Values, name: &str, text: u32, span: Span) -> R<()> {
        let keyframes = unvendor(name) == "keyframes";
        let bare = keyframes || name == "font-face";
        let node = self.add_block(v, Kind::At, text, 0, None, span)?;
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

    /// Goes into `node`, where a copy of the current rule goes around what is
    /// printed.
    fn enter_below_rule(&mut self, node: u32) {
        let mut parent = node;
        if self.at.rule != NONE && !self.at.nested {
            parent = self.out.add_like(node, self.at.rule_node, Kind::Rule, self.at.rule, self.at.rule_node);
        }
        self.enter(Place { parent, ..self.at });
    }

    /// Adds a block, first climbing out of nodes that it cannot nest in: rules,
    /// and `@media` that `media` was merged from.
    fn add_block(&mut self, v: &mut Values, kind: Kind, a: u32, b: u32, media: Option<Media>, span: Span) -> R<u32> {
        if self.at.nested {
            return Ok(self.out.add(self.at.parent, kind, a, b, span));
        }
        let parent = self.block_parent(v, |media_table, n| media.is_some_and(|m| media_table.merged_from(m, n)))?;
        Ok(self.out.add(parent, kind, a, b, span))
    }

    /// The node for a new block, which climbs out of the `@media` lists that
    /// `through` names.
    fn block_parent(&mut self, v: &mut Values, through: impl Fn(&MediaTable, u32) -> bool) -> R<u32> {
        let mut parent = self.at.parent;
        loop {
            let n = &self.out.nodes[parent as usize];
            let through = match n.kind {
                Kind::Rule => true,
                Kind::Media => through(&self.media, n.b),
                _ => false,
            };
            if !through {
                break;
            }
            parent = n.parent;
        }
        if self.has_following(v, parent)? {
            let p = self.out.nodes[parent as usize];
            let last = self.out.last_child(p.parent);
            let l = &self.out.nodes[last as usize];
            parent = if l.kind == p.kind && l.a == p.a { last } else { self.out.copy(parent) };
        }
        Ok(parent)
    }

    /// Whether anything visible follows `node` in its parent.
    fn has_following(&mut self, v: &mut Values, node: u32) -> R<bool> {
        if self.out.nodes[node as usize].next == NONE {
            return Ok(false);
        }
        if self.shows_after(node, &|n| !self.sels.sel_invisible(self.out.nodes[n as usize].a)) {
            return Ok(true);
        }
        if !self.shows_after(node, &|_| true) {
            return Ok(false);
        }
        // An `@extend` may have revealed a rule by now.
        self.looked = true;
        if self.extends.is_empty() {
            return Ok(false);
        }
        if self.modules.in_part() {
            // Those outside of the imported file do not count yet.
            return unsupported("a hidden rule after an at-rule, in or next to an imported file that uses modules");
        }
        let graph = self.modules.so_far();
        let steps = self.steps(&graph);
        let changed = self.extends.run(v, &mut self.sels, &self.out, steps, &graph, NONE)?.0;
        Ok(self.shows_after(node, &|n| !self.sels.sel_invisible(self.out.selector(n, &changed))))
    }

    fn shows_after(&self, node: u32, shows: &impl Fn(u32) -> bool) -> bool {
        let mut at = self.out.nodes[node as usize].next;
        while at != NONE {
            if self.node_counts(at, shows) {
                return true;
            }
            at = self.out.nodes[at as usize].next;
        }
        false
    }

    /// Visibility while the stylesheet still runs. `shows` says it for the
    /// selector of a rule.
    fn node_counts(&self, node: u32, shows: &impl Fn(u32) -> bool) -> bool {
        match self.out.nodes[node as usize].kind {
            Kind::Rule if !shows(node) => false,
            Kind::Rule | Kind::Media | Kind::Supports | Kind::Keyframe => {
                self.out.children(node).any(|child| self.node_counts(child, shows))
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
    pub fn declaration(&mut self, name: [&str; 2], colon: &str, value: &str, span: Span) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        self.out.declaration(self.at.parent, name, colon, value, span);
    }

    /// Whether `first_in` has to know.
    pub fn watched(&self) -> bool {
        self.out.watched
    }

    /// Where the output is, for `lines_since`.
    pub fn lines(&self) -> (usize, usize, u32, u32, u32) {
        let marks = self.out.map.as_ref().map_or(0, |map| map.marks.len());
        let Out { nodes, invalid, text, .. } = &self.out;
        (nodes.len(), invalid.len(), self.extends.len(), text.len() as u32, marks as u32)
    }

    /// The declarations printed since then. None if there was anything else.
    pub fn lines_since(&self, before: (usize, usize, u32, u32, u32)) -> Option<Lines> {
        let now = self.lines();
        let (from, to) = (before.3, now.3);
        if (now.1, now.2) != (before.1, before.2) {
            return None;
        }
        self.out.lines(self.at.parent, before.0, (from, to), (before.4, now.4))
    }

    /// Prints them again.
    pub fn repeat(&mut self, lines: Lines) {
        if !lines.is_empty() {
            self.at.parent = self.out.leaf_parent(self.at.parent);
            self.out.repeat_lines(self.at.parent, lines);
        }
    }

    /// Notes that the declaration printed last has a value that CSS cannot hold.
    pub fn invalidate(&mut self, e: Box<Error>) {
        self.out.invalid.push((self.out.text.len() as u32, e));
    }

    /// Prints an at-rule without a block.
    pub fn statement(&mut self, text: u32, span: Span) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        self.out.add(self.at.parent, Kind::AtLeaf, text, 0, span);
    }

    /// Prints a comment that began at `column`.
    pub fn comment(&mut self, text: &str, column: usize, span: Span) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        let before = self.out.last_child(self.at.parent);
        let node = self.out.comment(self.at.parent, text, column, span);
        if self.at.parent == self.modules.root() {
            self.modules.comment(node, before);
        }
    }

    /// Prints a plain CSS `@import`. At the top level it goes before anything
    /// but comments.
    pub fn import(&mut self, text: u32, span: Span) {
        self.at.parent = self.out.leaf_parent(self.at.parent);
        let root = self.modules.root();
        if self.at.parent != root {
            self.out.add(self.at.parent, Kind::Import, text, 0, span);
            return;
        }
        let node = self.out.add_aside(root, Kind::Import, text, 0, span);
        self.place_import(root, node);
    }

    pub fn extend(&mut self, v: &mut Values, text: u32, optional: bool, span: Span) -> R<()> {
        let node = self.at.rule_node;
        if self.at.rule == NONE {
            return error("@extend may only be used within style rules.");
        }
        let media = self.at.media.map(|m| (self.media.text(m.list), m.block));
        let site = Site { node, media, module: self.modules.now(), span };
        let before = self.extends.len();
        self.modules.extends();
        self.extends.add(v, &mut self.sels, &self.out, text, optional, site)?;
        match self.stop {
            Some(Step::Extend(i)) if (before..self.extends.len()).contains(&i) => error(""),
            _ => Ok(()),
        }
    }

    /// Calls a function of `sass:selector`.
    pub fn selector_function(&mut self, v: &mut Values, function: OfSelectors, a: &[V]) -> R<V> {
        let done = self.sels.call(v, &self.out, function, a);
        self.take_adjacent().iter().for_each(|(apart, _)| v.said.push(adjacent_compounds(apart)));
        done
    }

    /// The value of `&`.
    pub fn parent_selector(&self, v: &mut Values) -> V {
        // `@at-root` leaves the rule but not its `&`.
        if self.at.outer_rule == NONE {
            return V::Null;
        }
        self.sels.selector_value(v, self.at.outer_rule)
    }

    /// An `@extend` so far that goes wrong across media queries.
    pub fn clash(&mut self, v: &mut Values) -> Option<Box<Error>> {
        (0..self.modules.count()).find_map(|module| {
            let graph = self.modules.graph(vec![module]);
            let steps = self.steps(&graph);
            self.extends.run(v, &mut self.sels, &self.out, steps, &graph, NONE).err().filter(|e| e.clash.is_some())
        })
    }

    // ---- modules --------------------------------------------------------

    /// What is printed until `leave_module` belongs to this module.
    pub fn enter_module(&mut self, module: u32) {
        let at = self.out.nodes.len() as u32;
        let root = match self.modules.root_of(module) {
            Some(root) => root,
            None => self.out.root(),
        };
        self.out.take_children(root);
        self.modules.enter(module, root, at);
        self.enter(Place::at(root));
    }

    pub fn leave_module(&mut self) {
        self.close();
        let next = self.out.nodes.len() as u32;
        self.modules.leave(&mut self.out, next);
    }

    /// What is printed until `end_part` belongs to a file that the running
    /// module imports and that uses modules itself.
    pub fn start_part(&mut self) {
        let root = self.out.root();
        self.modules.start_part(root);
        self.enter(Place { parent: root, ..self.at });
    }

    pub fn end_part(&mut self) -> Part {
        self.close();
        self.modules.end_part(&mut self.out)
    }

    /// Notes that the running module uses or forwards `module`. The comments
    /// so far go along with it if it just ran.
    pub fn uses(&mut self, module: u32, first: bool) {
        if first {
            self.modules.comments_before(&mut self.out, module);
        }
        self.modules.uses(module);
    }
}

impl Place {
    /// Outside of all blocks.
    fn at(root: u32) -> Place {
        Place {
            parent: root,
            rule: NONE,
            rule_node: NONE,
            outer_rule: NONE,
            outer_node: NONE,
            media: None,
            in_keyframes: false,
            in_at_rule: false,
            plain: false,
            nested: false,
        }
    }
}

/// Where text is not a percentage, and what is wrong there.
fn wrong_percentage(s: &[u8]) -> Option<(usize, &'static str)> {
    let digits = |from: usize| from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let sign = |at: usize| at + usize::from(matches!(s.get(at), Some(b'+' | b'-')));
    let mut at = usize::from(s.first() == Some(&b'+'));
    if !matches!(s.get(at), Some(b'0'..=b'9' | b'.')) {
        return Some((at, "Expected number."));
    }
    at = digits(at);
    if s.get(at) == Some(&b'.') {
        at = digits(at + 1);
    }
    if matches!(s.get(at), Some(b'e' | b'E')) {
        let from = sign(at + 1);
        at = digits(from);
        if at == from {
            return Some((at, "Expected digit."));
        }
    }
    match &s[at..] {
        b"%" => None,
        _ => Some((at, "expected \"%\".")),
    }
}

/// Puts spaces in place of comments.
fn without_comments(text: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(text);
    while let Some(start) = text.find("/*") {
        let end = text[start + 2..].find("*/").map_or(text.len(), |i| start + i + 4);
        text = format!("{}{}{}", &text[..start], " ".repeat(end - start), &text[end..]).into();
    }
    text
}

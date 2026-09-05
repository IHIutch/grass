use std::cell::{Ref, RefCell, RefMut};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ast::CssStmt;
use crate::selector::ExtendedSelector;

#[derive(Debug, Clone)]
pub(super) struct CssTree {
    // None is tombstone
    stmts: Vec<RefCell<Option<CssStmt>>>,
    pub parent_to_child: FxHashMap<CssTreeIdx, Vec<CssTreeIdx>>,
    pub child_to_parent: FxHashMap<CssTreeIdx, CssTreeIdx>,
    /// Maps each child to its index within its parent's children list.
    /// Enables O(1) lookup in has_following_sibling instead of O(n) scan.
    child_position: FxHashMap<CssTreeIdx, usize>,
    /// Nodes hidden from output but preserved for cloning (load-css templates).
    hidden: FxHashSet<CssTreeIdx>,
    /// Single-entry memo for `has_following_sibling`: (queried node, result).
    /// The query only inspects the queried node's OWN siblings (never its
    /// children), so appending children to the same queried node repeatedly
    /// -- the common case of many declarations added to one style rule --
    /// can reuse the cached answer. Any mutation that could change a
    /// following sibling's visibility (a new sibling inserted, or an
    /// existing selector rewritten by `@extend`) must invalidate it; see
    /// `add_child`, `link_child_to_parent`, and `invalidate_suffix_cache`.
    suffix_cache: Option<(CssTreeIdx, bool)>,
}

#[derive(Debug, Copy, Clone, Hash, Eq, PartialEq, PartialOrd, Ord)]
#[repr(transparent)]
pub(super) struct CssTreeIdx(usize);

impl CssTree {
    pub const ROOT: CssTreeIdx = CssTreeIdx(0);

    pub fn new() -> Self {
        let mut tree = Self {
            stmts: Vec::new(),
            parent_to_child: FxHashMap::default(),
            child_to_parent: FxHashMap::default(),
            child_position: FxHashMap::default(),
            hidden: FxHashSet::default(),
            suffix_cache: None,
        };

        tree.stmts.push(RefCell::new(None));

        tree
    }

    pub fn get(&self, idx: CssTreeIdx) -> Ref<'_, Option<CssStmt>> {
        self.stmts[idx.0].borrow()
    }

    pub fn get_mut(&self, idx: CssTreeIdx) -> RefMut<'_, Option<CssStmt>> {
        self.stmts[idx.0].borrow_mut()
    }

    pub fn finish(self) -> Vec<CssStmt> {
        // Collect all hidden nodes and their descendants.
        let mut all_hidden = self.hidden.clone();
        if !all_hidden.is_empty() {
            let mut stack: Vec<CssTreeIdx> = self.hidden.iter().copied().collect();
            while let Some(idx) = stack.pop() {
                if let Some(children) = self.parent_to_child.get(&idx) {
                    for &child in children {
                        if all_hidden.insert(child) {
                            stack.push(child);
                        }
                    }
                }
            }
        }

        let mut idx = 1;

        while idx < self.stmts.len() - 1 {
            if all_hidden.contains(&CssTreeIdx(idx))
                || self.stmts[idx].borrow().is_none()
                || !self.has_children(CssTreeIdx(idx))
            {
                idx += 1;
                continue;
            }

            self.apply_children(CssTreeIdx(idx));

            idx += 1;
        }

        self.stmts
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !all_hidden.contains(&CssTreeIdx(*i)))
            .filter_map(|(_, cell)| RefCell::into_inner(cell))
            .collect()
    }

    fn apply_children(&self, parent: CssTreeIdx) {
        for &child in &self.parent_to_child[&parent] {
            if self.has_children(child) {
                self.apply_children(child);
            }

            match self.stmts[child.0].borrow_mut().take() {
                Some(child) => self.add_child_to_parent(child, parent),
                None => continue,
            };
        }
    }

    fn has_children(&self, parent: CssTreeIdx) -> bool {
        self.parent_to_child.contains_key(&parent)
    }

    fn add_child_to_parent(&self, child: CssStmt, parent_idx: CssTreeIdx) {
        RefMut::map(self.stmts[parent_idx.0].borrow_mut(), |parent| {
            match parent {
                Some(CssStmt::RuleSet { body, .. }) => body.push(child),
                Some(CssStmt::Style(..) | CssStmt::Comment(..) | CssStmt::Import(..)) | None => {
                    unreachable!()
                }
                Some(CssStmt::Media(media, ..)) => {
                    media.body.push(child);
                }
                Some(CssStmt::UnknownAtRule(at_rule, ..)) => {
                    at_rule.body.push(child);
                }
                Some(CssStmt::Supports(supports, ..)) => {
                    supports.body.push(child);
                }
                Some(CssStmt::KeyframesRuleSet(keyframes)) => {
                    keyframes.body.push(child);
                }
            };
            parent
        });
    }

    pub fn add_child(&mut self, child: CssStmt, parent_idx: CssTreeIdx) -> CssTreeIdx {
        let child_idx = self.add_stmt_inner(child);
        let children = self.parent_to_child.entry(parent_idx).or_default();
        let pos = children.len();
        children.push(child_idx);
        self.child_to_parent.insert(child_idx, parent_idx);
        self.child_position.insert(child_idx, pos);
        self.invalidate_suffix_cache_unless(parent_idx);
        child_idx
    }

    pub fn link_child_to_parent(&mut self, child_idx: CssTreeIdx, parent_idx: CssTreeIdx) {
        let children = self.parent_to_child.entry(parent_idx).or_default();
        let pos = children.len();
        children.push(child_idx);
        self.child_to_parent.insert(child_idx, parent_idx);
        self.child_position.insert(child_idx, pos);
        self.invalidate_suffix_cache_unless(parent_idx);
    }

    /// Drop the `has_following_sibling` memo unless `mutated_parent` is
    /// exactly the memoized query's own node. Appending a child to the
    /// memoized node itself can't change whether that node HAS a following
    /// sibling (the query never looks at the node's own children), so that
    /// one case is safe to keep; anything else -- a new sibling inserted
    /// anywhere, including under a different parent -- can change some
    /// live node's visibility and must invalidate.
    fn invalidate_suffix_cache_unless(&mut self, mutated_parent: CssTreeIdx) {
        if self
            .suffix_cache
            .is_some_and(|(cached, _)| cached == mutated_parent)
        {
            return;
        }
        self.suffix_cache = None;
    }

    /// Unconditionally drop the `has_following_sibling` memo. Call this
    /// whenever a mutation can change a node's visibility without going
    /// through `add_child`/`link_child_to_parent` -- currently only
    /// `@extend` rewriting an already-registered, shared selector in place
    /// (`ExtendedSelector::set_inner`, driven from outside this module).
    pub fn invalidate_suffix_cache(&mut self) {
        self.suffix_cache = None;
    }

    pub fn has_following_sibling(&mut self, child: CssTreeIdx) -> bool {
        if child == Self::ROOT {
            return false;
        }

        if let Some((cached_child, result)) = self.suffix_cache {
            if cached_child == child {
                return result;
            }
        }

        let parent_idx = self.child_to_parent.get(&child).unwrap();
        let parent_children = self.parent_to_child.get(parent_idx).unwrap();

        // Use stored position index for O(1) lookup instead of O(n) scan.
        let child_pos = self.child_position[&child];

        // Check if any sibling after `child` would produce visible output.
        let mut result = false;
        for &sibling in &parent_children[child_pos + 1..] {
            let stmt = self.stmts[sibling.0].borrow();
            match &*stmt {
                None => {
                    // Tombstone — represents a moved/merged node.
                    // Conservatively treat as a visible sibling.
                    result = true;
                    break;
                }
                Some(s) => {
                    if self.is_stmt_visible(sibling, s) {
                        result = true;
                        break;
                    }
                }
            }
        }

        self.suffix_cache = Some((child, result));
        result
    }

    /// Check if a statement would produce visible output during tree building.
    /// Unlike is_invisible(), this checks the parent_to_child map for children
    /// since CssStmt bodies are not populated until finish().
    pub(crate) fn is_stmt_visible(&self, idx: CssTreeIdx, stmt: &CssStmt) -> bool {
        match stmt {
            CssStmt::Media(..) | CssStmt::Supports(..) => {
                // A media/supports rule is visible if it has any visible children
                self.has_visible_child(idx)
            }
            CssStmt::RuleSet { selector, .. } => {
                // A placeholder ruleset is normally invisible, but it may
                // become visible when a later @extend mutates its shared
                // selector. Count it while deciding whether an intervening
                // nested at-rule needs a parent copy; final serialization
                // still applies the normal invisibility check.
                (!selector.is_invisible() || selector.contains_placeholder())
                    && self.has_visible_child(idx)
            }
            // Styles, comments, imports, unknown at-rules, keyframes are always visible
            _ => true,
        }
    }

    /// Recursively check if a node has any visible children in the tree.
    pub(crate) fn has_visible_child(&self, idx: CssTreeIdx) -> bool {
        let Some(children) = self.parent_to_child.get(&idx) else {
            return false;
        };
        children.iter().any(|&child_idx| {
            let stmt = self.stmts[child_idx.0].borrow();
            match &*stmt {
                None => false, // tombstone
                Some(s) => self.is_stmt_visible(child_idx, s),
            }
        })
    }

    /// Check if the last child of `grandparent_idx` is a media rule with the
    /// same query as the media rule at `parent_idx`. Used for merging consecutive
    /// siblings with matching media queries after bubbling.
    pub fn last_matching_media_sibling(
        &self,
        parent_idx: CssTreeIdx,
        grandparent_idx: CssTreeIdx,
    ) -> Option<CssTreeIdx> {
        let children = self.parent_to_child.get(&grandparent_idx)?;
        let &last = children.last()?;

        if last == parent_idx {
            return None;
        }

        let parent_stmt = self.stmts[parent_idx.0].borrow();
        let last_stmt = self.stmts[last.0].borrow();

        match (&*parent_stmt, &*last_stmt) {
            (Some(CssStmt::Media(parent_media, _)), Some(CssStmt::Media(last_media, _))) => {
                if parent_media.query == last_media.query {
                    Some(last)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub fn add_stmt(&mut self, child: CssStmt, parent: Option<CssTreeIdx>) -> CssTreeIdx {
        match parent {
            Some(parent) => self.add_child(child, parent),
            None => self.add_child(child, Self::ROOT),
        }
    }

    /// Returns the number of children currently under `parent`.
    pub fn child_count(&self, parent: CssTreeIdx) -> usize {
        self.parent_to_child
            .get(&parent)
            .map_or(0, |children| children.len())
    }

    /// Returns the CssTreeIdx values of children under `parent`, starting at
    /// index `start`. Used to identify which ROOT children were added during
    /// a module's execution.
    pub fn root_children_from(&self, start: usize) -> Vec<CssTreeIdx> {
        self.parent_to_child
            .get(&Self::ROOT)
            .map_or_else(Vec::new, |children| children[start..].to_vec())
    }

    /// Deep-clone a subtree rooted at `idx` into a new parent.
    /// RuleSet selectors get new independent ExtendedSelectors so that
    /// @extend mutations don't bleed between the original and clone.
    /// Returns (new_root_idx, mapping from old ExtendedSelector Rc ptrs to new ones).
    pub fn clone_subtree(
        &mut self,
        idx: CssTreeIdx,
        new_parent: CssTreeIdx,
        selector_map: &mut FxHashMap<usize, ExtendedSelector>,
    ) -> CssTreeIdx {
        let cloned_stmt = {
            let stmt = self.stmts[idx.0].borrow();
            match &*stmt {
                None => {
                    // Tombstone — skip it
                    return idx;
                }
                Some(CssStmt::RuleSet {
                    selector,
                    is_group_end,
                    ..
                }) => {
                    let old_ptr = selector.rc_ptr();
                    let new_selector = ExtendedSelector::new(selector.as_selector_list().clone());
                    selector_map.insert(old_ptr, new_selector.clone());
                    CssStmt::RuleSet {
                        selector: new_selector,
                        body: Vec::new(),
                        is_group_end: *is_group_end,
                        source_span: None,
                    }
                }
                Some(other) => other.clone(),
            }
        };

        let new_idx = self.add_child(cloned_stmt, new_parent);

        // Recursively clone children
        let children: Vec<CssTreeIdx> = self.parent_to_child.get(&idx).cloned().unwrap_or_default();

        for child_idx in children {
            self.clone_subtree(child_idx, new_idx, selector_map);
        }

        new_idx
    }

    /// Check if a node is in the hidden set.
    pub fn is_hidden(&self, idx: CssTreeIdx) -> bool {
        self.hidden.contains(&idx)
    }

    /// Mark a node as hidden. It will be excluded from finish() output.
    pub fn hide(&mut self, idx: CssTreeIdx) {
        self.hidden.insert(idx);
    }

    /// Clone a subtree into a hidden area (no parent in the visible tree).
    /// The cloned nodes are marked hidden and won't appear in finish() output,
    /// but remain available for future clone_subtree calls.
    pub fn clone_subtree_hidden(
        &mut self,
        idx: CssTreeIdx,
        selector_map: &mut FxHashMap<usize, ExtendedSelector>,
    ) -> CssTreeIdx {
        let cloned_stmt = {
            let stmt = self.stmts[idx.0].borrow();
            match &*stmt {
                None => return idx,
                Some(CssStmt::RuleSet {
                    selector,
                    is_group_end,
                    ..
                }) => {
                    let old_ptr = selector.rc_ptr();
                    let new_selector = ExtendedSelector::new(selector.as_selector_list().clone());
                    selector_map.insert(old_ptr, new_selector.clone());
                    CssStmt::RuleSet {
                        selector: new_selector,
                        body: Vec::new(),
                        is_group_end: *is_group_end,
                        source_span: None,
                    }
                }
                Some(other) => other.clone(),
            }
        };

        let new_idx = self.add_stmt_inner(cloned_stmt);
        self.hidden.insert(new_idx);

        // Recursively clone children
        let children: Vec<CssTreeIdx> = self.parent_to_child.get(&idx).cloned().unwrap_or_default();

        for child_idx in children {
            let cloned_child = self.clone_subtree_hidden(child_idx, selector_map);
            let children_list = self.parent_to_child.entry(new_idx).or_default();
            let pos = children_list.len();
            children_list.push(cloned_child);
            self.child_to_parent.insert(cloned_child, new_idx);
            self.child_position.insert(cloned_child, pos);
        }

        new_idx
    }

    fn add_stmt_inner(&mut self, stmt: CssStmt) -> CssTreeIdx {
        let idx = CssTreeIdx(self.stmts.len());
        self.stmts.push(RefCell::new(Some(stmt)));

        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::MediaRule;

    fn comment() -> CssStmt {
        // Always visible (`is_stmt_visible`'s catch-all).
        let mut codemap = codemap::CodeMap::new();
        let file = codemap.add_file("test".into(), "test".into());
        CssStmt::Comment(String::new(), file.span.subspan(0, 0))
    }

    fn empty_media() -> CssStmt {
        // Invisible until it gains a CssTree child: `is_stmt_visible` for
        // Media defers entirely to `has_visible_child`, which looks at
        // `parent_to_child`, not `MediaRule::body` -- so this needs no
        // query/span fields to behave like a real empty `@media {}`.
        CssStmt::Media(
            MediaRule {
                query: Vec::new(),
                body: Vec::new(),
                query_span: None,
                at_rule_span: None,
            },
            false,
        )
    }

    #[test]
    fn no_following_sibling_is_false_by_construction() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));
    }

    #[test]
    fn cached_false_is_reused_when_a_sibling_is_spliced_in_without_going_through_the_mutation_api()
    {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));

        // Splice a new, visible sibling into ROOT's children directly,
        // bypassing `add_child`/`link_child_to_parent` and therefore the
        // invalidation hook they carry. This is not a real mutation path in
        // the visitor -- it exists only to prove the memo is consulted: if
        // `has_following_sibling` recomputed from scratch every call, this
        // sibling would flip the answer to `true` immediately.
        let ghost = tree.add_stmt_inner(comment());
        tree.parent_to_child
            .entry(CssTree::ROOT)
            .or_default()
            .push(ghost);

        assert!(
            !tree.has_following_sibling(p),
            "expected the memoized `false` to be reused, proving the query is cached"
        );
    }

    #[test]
    fn adding_a_child_under_a_different_parent_invalidates_the_cache() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));

        // A real new sibling of `p`, added through the public API this time.
        tree.add_child(comment(), CssTree::ROOT);

        assert!(
            tree.has_following_sibling(p),
            "a new visible sibling must invalidate the memoized answer"
        );
    }

    #[test]
    fn link_child_to_parent_invalidates_the_cache_like_add_child() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));

        let relinked = tree.add_stmt_inner(comment());
        tree.link_child_to_parent(relinked, CssTree::ROOT);

        assert!(tree.has_following_sibling(p));
    }

    #[test]
    fn appending_children_to_the_queried_node_itself_keeps_the_cached_answer_correct() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));

        // Many "declarations" landing on `p` itself -- the hot path this
        // cache exists for -- must never change whether `p` HAS a following
        // sibling, since that query only inspects `p`'s siblings, not its
        // children.
        for _ in 0..64 {
            tree.add_child(comment(), p);
        }

        assert!(!tree.has_following_sibling(p));
    }

    #[test]
    fn a_following_sibling_that_gains_a_visible_child_is_detected_not_reused_stale() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let media = tree.add_child(empty_media(), CssTree::ROOT);

        // The empty `@media {}` has no children yet, so it's invisible; the
        // memo now holds (p, false).
        assert!(!tree.has_following_sibling(p));

        // Give the previously-empty media rule a real child -- the CssTree
        // analogue of `@extend` flipping an already-registered selector from
        // invisible to visible: a mutation to a node OTHER than `p` that
        // changes an already-scanned follower's visibility.
        tree.add_child(comment(), media);

        assert!(
            tree.has_following_sibling(p),
            "must recompute rather than reuse the stale cached `false`"
        );
    }

    #[test]
    fn a_tombstoned_follower_is_conservatively_treated_as_visible() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let media = tree.add_child(empty_media(), CssTree::ROOT);

        assert!(!tree.has_following_sibling(p));

        // Tombstone the follower directly, mirroring what `finish()`'s
        // `apply_children` does to a node it has already folded into its
        // parent's body. `has_following_sibling` must treat a tombstoned
        // successor as conservatively visible rather than skipping it.
        *tree.stmts[media.0].borrow_mut() = None;
        tree.invalidate_suffix_cache();

        assert!(tree.has_following_sibling(p));
    }
}

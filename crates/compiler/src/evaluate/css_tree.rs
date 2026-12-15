use std::cell::{Ref, RefCell, RefMut};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ast::CssStmt;
use crate::selector::ExtendedSelector;

/// # `suffix_cache` invalidation: every mutation path, audited
///
/// `has_following_sibling` inspects exactly two things: `child_position`
/// (to find the queried node's own slot in its parent's children) and the
/// visibility (recursively, `is_stmt_visible`/`has_visible_child`) of every
/// node after that slot. Anything that can change either of those for the
/// currently memoized node must invalidate `suffix_cache`. Every way the
/// tree or a statement's content changes, and why it does or doesn't need
/// to invalidate:
///
/// - [`CssTree::add_child`] / [`CssTree::link_child_to_parent`] append a
///   child to `parent_to_child[parent_idx]`. [`CssTree::invalidate_suffix_cache_unless`]
///   keeps the memo only when `parent_idx` is exactly the memoized node
///   itself -- appending a child UNDER the memoized node can't change
///   whether THAT node has a following sibling, since the query never
///   looks at its own children. `parent_idx` being anything else (in
///   particular the memoized node's own PARENT, i.e. a brand new sibling
///   of the memoized node -- but conservatively also anywhere else in the
///   tree) invalidates.
/// - [`CssTree::get_mut`] hands out a `RefMut` the caller can do anything
///   with (rewrite a selector, blank a node to a tombstone via
///   `*get_mut(idx) = None`, ...); there's no way to inspect what a caller
///   will do with it before it does it, so it invalidates unconditionally
///   on acquisition rather than trusting every current and future caller to
///   remember to.
/// - [`CssTree::clone_subtree`] only ever mutates the tree by calling
///   `add_child` (once per cloned node); already covered.
/// - [`CssTree::clone_subtree_hidden`] mints brand-new `CssTreeIdx`es via
///   `add_stmt_inner` and links them ONLY to each other (child to new
///   parent), bypassing `add_child`. Safe without invalidating not merely
///   because the ids are new, but because the whole cloned subtree stays
///   detached: none of its nodes are ever linked in as a child of any
///   EXISTING node, so it can't be reached by walking any already-queried
///   node's sibling list -- it cannot be part of the suffix any memoized
///   answer depends on.
/// - [`CssTree::hide`] only inserts into `hidden`, which `finish()`'s final
///   output pass consults to drop nodes from the result. Neither
///   `is_stmt_visible` nor `has_visible_child` ever reads `hidden` -- it
///   cannot change any `has_following_sibling` answer while the tree is
///   still being built. Safe without invalidating.
/// - `add_stmt` is a thin wrapper around `add_child`; already covered.
/// - Shared-selector mutation via `ExtendedSelector::set_inner` -- the
///   `@extend` path (`ExtensionStore::add_extension`, `add_extensions`,
///   `register_existing_selector`, all in `crate::selector::extend`) --
///   mutates the selector's own `Rc<RefCell<SelectorList>>` directly and
///   NEVER goes through this module's `stmts`/`get_mut` at all, so it
///   cannot self-invalidate. The `crates/compiler/src/evaluate/visitor.rs`
///   call sites that invoke these call `invalidate_suffix_cache()`
///   explicitly immediately after.
/// - The `pub` `parent_to_child`/`child_to_parent` maps are read directly
///   from visitor.rs in several places (audited: every current access is a
///   `.get(...)` read, never a write). A future direct write there would
///   silently bypass this invalidation and is not caught by any test; this
///   is a residual risk of the fields being `pub` rather than encapsulated,
///   accepted here as out of scope for this perf fix.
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
    /// See the invalidation audit in this struct's doc comment.
    suffix_cache: Option<(CssTreeIdx, bool)>,
    /// Test-only: counts full rescans (cache misses) in `has_following_sibling`,
    /// so tests can prove a call was a cache HIT (memoized) rather than only
    /// checking that its answer happens to be correct -- a correct answer
    /// alone doesn't distinguish "reused the memo" from "recomputed and got
    /// the same result anyway."
    #[cfg(test)]
    recompute_count: u32,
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
            #[cfg(test)]
            recompute_count: 0,
        };

        tree.stmts.push(RefCell::new(None));

        tree
    }

    pub fn get(&self, idx: CssTreeIdx) -> Ref<'_, Option<CssStmt>> {
        self.stmts[idx.0].borrow()
    }

    /// Hands out a mutable view of a statement. Unconditionally invalidates
    /// the `has_following_sibling` memo: a caller holding this can rewrite
    /// the statement into anything (change a selector's visibility, replace
    /// it with a tombstone, ...), and there is no way to inspect what it
    /// will do with the `RefMut` before it does it. Proactively invalidating
    /// here means callers never need to remember to do it themselves.
    pub fn get_mut(&mut self, idx: CssTreeIdx) -> RefMut<'_, Option<CssStmt>> {
        self.suffix_cache = None;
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

        #[cfg(test)]
        {
            self.recompute_count += 1;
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

    /// Borrows the ROOT children starting at index `start`. Used to identify
    /// which ROOT children were added during a module's execution. Callers
    /// that mutate the tree while walking the result must copy it first.
    pub fn root_children_from(&self, start: usize) -> &[CssTreeIdx] {
        self.parent_to_child
            .get(&Self::ROOT)
            .map_or(&[], |children| &children[start..])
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

    /// Hide every ROOT child from index `start` onward. Like [`Self::hide`],
    /// this only touches `hidden`, so it leaves the sibling memo intact.
    pub fn hide_root_children_from(&mut self, start: usize) {
        if let Some(children) = self.parent_to_child.get(&Self::ROOT) {
            self.hidden.extend(children[start..].iter().copied());
        }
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
    fn repeated_queries_on_the_same_node_hit_the_cache_not_a_rescan() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);

        assert!(!tree.has_following_sibling(p));
        assert_eq!(
            tree.recompute_count, 1,
            "the first query for a node must do real work"
        );

        // Direct instrumentation, not just a correct-looking output: repeat
        // the identical query several times and confirm `recompute_count`
        // does NOT advance. A no-op/always-recompute implementation would
        // also return `false` here (there is genuinely no following
        // sibling), so checking the answer alone can't distinguish "reused
        // the memo" from "recomputed and got the same result anyway."
        for _ in 0..10 {
            assert!(!tree.has_following_sibling(p));
        }
        assert_eq!(
            tree.recompute_count, 1,
            "repeated queries for the same, unchanged node must hit the cache"
        );
    }

    #[test]
    fn adding_a_child_under_a_different_parent_invalidates_the_cache() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // A real new sibling of `p`, added through the public API this time.
        tree.add_child(comment(), CssTree::ROOT);

        assert!(
            tree.has_following_sibling(p),
            "a new visible sibling must invalidate the memoized answer"
        );
        assert_eq!(
            tree.recompute_count, 2,
            "the invalidated query must actually rescan, not coincidentally answer true"
        );
    }

    #[test]
    fn link_child_to_parent_invalidates_the_cache_like_add_child() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        let relinked = tree.add_stmt_inner(comment());
        tree.link_child_to_parent(relinked, CssTree::ROOT);

        assert!(tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 2);
    }

    #[test]
    fn clone_subtree_invalidates_the_cache_like_a_literal_add_child() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // A template subtree parented under `p` ITSELF: adding it is safe
        // and doesn't invalidate (children of `p` never affect whether `p`
        // has a following sibling), so the memo survives until the clone.
        let template_root = tree.add_child(comment(), p);
        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // `clone_subtree` is the load-css/module-reuse path: it recurses
        // through `add_child` for every node it creates rather than
        // touching the maps directly, so cloning the template as a new
        // ROOT child (a new sibling of `p`) must invalidate exactly like a
        // literal nested rule would.
        let mut selector_map = FxHashMap::default();
        tree.clone_subtree(template_root, CssTree::ROOT, &mut selector_map);

        assert!(
            tree.has_following_sibling(p),
            "cloning a visible template subtree as a new sibling of `p` must invalidate the memo"
        );
        assert_eq!(tree.recompute_count, 2);
    }

    #[test]
    fn appending_children_to_the_queried_node_itself_keeps_the_cached_answer_correct() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // Many "declarations" landing on `p` itself -- the hot path this
        // cache exists for -- interleaved with the SAME query every
        // insertion (mirroring add_child_to_current_parent's real call
        // pattern: query, then insert, every declaration). `recompute_count`
        // staying at 1 throughout proves every one of these queries was a
        // cache hit, not merely that the final answer happens to be
        // correct -- a query that recomputed from scratch every time would
        // print the same (correct) `false` here just as well.
        for _ in 0..64 {
            tree.add_child(comment(), p);
            assert!(!tree.has_following_sibling(p));
        }

        assert_eq!(
            tree.recompute_count, 1,
            "64 legal same-parent insertions, each followed by a query, must not cause a single rescan"
        );
    }

    #[test]
    fn a_following_sibling_that_gains_a_visible_child_is_detected_not_reused_stale() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let media = tree.add_child(empty_media(), CssTree::ROOT);

        // The empty `@media {}` has no children yet, so it's invisible; the
        // memo now holds (p, false).
        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // Give the previously-empty media rule a real child -- the CssTree
        // analogue of `@extend` flipping an already-registered selector from
        // invisible to visible: a mutation to a node OTHER than `p` that
        // changes an already-scanned follower's visibility.
        tree.add_child(comment(), media);

        assert!(
            tree.has_following_sibling(p),
            "must recompute rather than reuse the stale cached `false`"
        );
        assert_eq!(tree.recompute_count, 2);
    }

    #[test]
    fn get_mut_invalidates_the_cache_even_with_no_explicit_invalidate_call() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let media = tree.add_child(empty_media(), CssTree::ROOT);

        assert!(!tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // Tombstone the follower via the same public, general-purpose
        // mutable-access API a real caller would use -- with NO explicit
        // `invalidate_suffix_cache()` call here. `get_mut` itself must be
        // the thing that invalidates; nothing else does in this test.
        *tree.get_mut(media) = None;

        assert!(
            tree.has_following_sibling(p),
            "get_mut must invalidate proactively on acquisition, not rely on the caller to remember"
        );
        assert_eq!(tree.recompute_count, 2);
    }

    #[test]
    fn a_tombstoned_follower_is_conservatively_treated_as_visible() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let media = tree.add_child(empty_media(), CssTree::ROOT);

        assert!(!tree.has_following_sibling(p));

        // Tombstone the follower via `get_mut` (which invalidates on its
        // own -- see `get_mut_invalidates_the_cache_even_with_no_explicit_invalidate_call`),
        // mirroring what `finish()`'s `apply_children` does to a node it has
        // already folded into its parent's body. `has_following_sibling`
        // must treat a tombstoned successor as conservatively visible
        // rather than skipping it.
        *tree.get_mut(media) = None;

        assert!(tree.has_following_sibling(p));
    }

    #[test]
    fn hide_does_not_invalidate_because_visibility_checks_never_consult_it() {
        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let visible_sibling = tree.add_child(comment(), CssTree::ROOT);

        assert!(tree.has_following_sibling(p));
        assert_eq!(tree.recompute_count, 1);

        // `hide` only affects `finish()`'s final output pass; neither
        // `is_stmt_visible` nor `has_visible_child` reads the `hidden` set,
        // so it provably cannot change a `has_following_sibling` answer
        // while the tree is still being built, and the memo is left alone.
        tree.hide(visible_sibling);

        assert!(tree.has_following_sibling(p));
        assert_eq!(
            tree.recompute_count, 1,
            "hide() must not have forced a rescan -- it can't affect this query's answer"
        );
    }

    fn parse_selector(text: &str, span: codemap::Span) -> crate::selector::SelectorList {
        let toks = crate::lexer::Lexer::new_from_string(text, span);
        crate::selector::SelectorParser::new(toks, false, true, span)
            .parse()
            .unwrap()
    }

    #[test]
    fn set_inner_on_a_shared_selector_needs_the_explicit_invalidate_hook() {
        let mut codemap = codemap::CodeMap::new();
        let file = codemap.add_file("test".into(), "test".into());
        let span = file.span.subspan(0, 0);

        // `:is(%ph)`: is_invisible() is true (its sole pseudo argument is an
        // all-placeholder selector list) but contains_placeholder() only
        // looks at top-level Placeholder components, not inside a Pseudo's
        // argument -- so `is_stmt_visible`'s `!is_invisible() ||
        // contains_placeholder()` guard starts false even though this
        // ruleset will have a real child. This is the real shape of a
        // selector `@extend` can flip from invisible to visible in place:
        // `.other { @extend %ph; }` rewrites this exact pseudo argument to
        // include `.other`.
        let shared = ExtendedSelector::new(parse_selector(":is(%ph)", span));
        // A second, independent handle to the SAME Rc<RefCell<SelectorList>>
        // -- standing in for the copy `ExtensionStore` holds in its own
        // registry, entirely separate from the tree's copy.
        let handle = shared.clone();

        let mut tree = CssTree::new();
        let p = tree.add_child(comment(), CssTree::ROOT);
        let follower = tree.add_child(
            CssStmt::RuleSet {
                selector: shared,
                body: Vec::new(),
                is_group_end: false,
                source_span: None,
            },
            CssTree::ROOT,
        );
        // A real child, so the follower's visibility is governed entirely
        // by the selector guard above, not by an empty has_visible_child.
        tree.add_child(comment(), follower);

        assert!(
            !tree.has_following_sibling(p),
            ":is(%ph) with no real alternative must be invisible"
        );
        let recompute_before = tree.recompute_count;

        // Mutate the SEPARATE handle, not the tree's own copy, exactly as
        // `ExtensionStore::add_extension`/`add_extensions`/
        // `register_existing_selector` (crate::selector::extend) do via
        // `ExtendedSelector::set_inner` -- entirely outside get_mut/add_child.
        handle.set_inner(parse_selector(":is(%ph, .other)", span));

        // No get_mut/add_child between the cached query above and here:
        // only the explicit hook below can fix up the now-stale memo. This
        // mirrors the visitor.rs call sites that invoke `set_inner`-driving
        // extend functions and then call `invalidate_suffix_cache()`
        // themselves.
        tree.invalidate_suffix_cache();

        assert!(
            tree.has_following_sibling(p),
            "set_inner on the shared handle must be observed once the explicit hook runs"
        );
        assert_eq!(tree.recompute_count, recompute_before + 1);
    }

    #[test]
    fn root_children_from_borrows_the_suffix_and_hiding_it_keeps_the_prefix() {
        let mut tree = CssTree::new();
        assert!(tree.root_children_from(0).is_empty());

        let before = tree.add_child(comment(), CssTree::ROOT);
        let nested_parent = tree.add_child(comment(), CssTree::ROOT);
        let nested = tree.add_child(comment(), nested_parent);
        let after = tree.add_child(comment(), CssTree::ROOT);

        assert_eq!(tree.root_children_from(0), &[before, nested_parent, after]);
        assert_eq!(tree.root_children_from(1), &[nested_parent, after]);
        assert!(tree.root_children_from(3).is_empty());

        tree.hide_root_children_from(1);
        assert!(!tree.is_hidden(before));
        assert!(tree.is_hidden(nested_parent));
        assert!(tree.is_hidden(after));
        assert!(
            !tree.is_hidden(nested),
            "only ROOT children are hidden; descendants follow their parent"
        );
    }
}

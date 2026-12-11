use std::{cell::RefCell, fmt, rc::Rc};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::common::{FxIndexSet, Identifier, ScopeMap};

pub(crate) trait MapView: fmt::Debug {
    type Value;
    fn get(&self, name: Identifier) -> Option<Self::Value>;
    fn remove(&self, name: Identifier) -> Option<Self::Value>;
    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value>;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn contains_key(&self, k: Identifier) -> bool;
    // todo: wildly ineffecient to return vec here, because of the arbitrary nesting of Self
    /// Keys in arbitrary order. Cheap; for membership and set building.
    fn keys(&self) -> Vec<Identifier>;
    /// Keys in declaration order, matching dart-sass's `LinkedHashMap`-backed
    /// views. Use only where order is observable (member enumeration,
    /// "first" diagnostics): it sorts.
    fn ordered_keys(&self) -> Vec<Identifier>;
    /// Entries in declaration order (see [`MapView::ordered_keys`]).
    fn iter(&self) -> Vec<(Identifier, Self::Value)>;
}

impl<T> MapView for Rc<dyn MapView<Value = T>> {
    type Value = T;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        (**self).get(name)
    }
    fn remove(&self, name: Identifier) -> Option<Self::Value> {
        (**self).remove(name)
    }
    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        (**self).insert(name, value)
    }
    fn len(&self) -> usize {
        (**self).len()
    }
    fn contains_key(&self, name: Identifier) -> bool {
        (**self).contains_key(name)
    }
    fn keys(&self) -> Vec<Identifier> {
        (**self).keys()
    }

    fn ordered_keys(&self) -> Vec<Identifier> {
        (**self).ordered_keys()
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        (**self).iter()
    }
}

#[derive(Debug)]
pub(crate) struct BaseMapView<T>(pub Rc<RefCell<ScopeMap<T>>>);

impl<T> Clone for BaseMapView<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct UnprefixedMapView<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone>(
    pub T,
    pub String,
    Rc<PrefixNameCache>,
);

#[derive(Debug, Clone)]
pub(crate) struct PrefixedMapView<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone>(
    pub T,
    pub String,
    Rc<PrefixNameCache>,
);

#[derive(Debug, Default)]
struct PrefixNameCache {
    prefixed: RefCell<FxHashMap<Identifier, Identifier>>,
    unprefixed: RefCell<FxHashMap<Identifier, Option<Identifier>>>,
}

impl PrefixNameCache {
    fn prefixed(&self, prefix: &str, name: Identifier) -> Identifier {
        if let Some(&mapped) = self.prefixed.borrow().get(&name) {
            return mapped;
        }

        let mapped = Identifier::from(format!("{prefix}{name}"));
        self.prefixed.borrow_mut().insert(name, mapped);
        mapped
    }

    fn unprefixed(&self, prefix: &str, name: Identifier) -> Option<Identifier> {
        if let Some(&mapped) = self.unprefixed.borrow().get(&name) {
            return mapped;
        }

        let mapped = name.as_str().strip_prefix(prefix).map(Identifier::from);
        self.unprefixed.borrow_mut().insert(name, mapped);
        mapped
    }
}

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> UnprefixedMapView<V, T> {
    pub fn new(map: T, prefix: String) -> Self {
        Self(map, prefix, Rc::new(PrefixNameCache::default()))
    }
}

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> PrefixedMapView<V, T> {
    pub fn new(map: T, prefix: String) -> Self {
        Self(map, prefix, Rc::new(PrefixNameCache::default()))
    }
}

impl<T: fmt::Debug + Clone> MapView for BaseMapView<T> {
    type Value = T;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        (*self.0).borrow().get(&name).cloned()
    }

    fn contains_key(&self, name: Identifier) -> bool {
        (*self.0).borrow().contains_key(&name)
    }

    fn len(&self) -> usize {
        (*self.0).borrow().len()
    }

    fn remove(&self, name: Identifier) -> Option<Self::Value> {
        // The remaining members keep their declaration order, like removal
        // from dart-sass's `LinkedHashMap`.
        (*self.0).borrow_mut().remove(&name)
    }

    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        (*self.0).borrow_mut().insert(name, value)
    }

    fn keys(&self) -> Vec<Identifier> {
        (*self.0).borrow().keys_unordered().copied().collect()
    }

    fn ordered_keys(&self) -> Vec<Identifier> {
        (*self.0).borrow().keys().copied().collect()
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        (*self.0)
            .borrow()
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect()
    }
}

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> MapView for UnprefixedMapView<V, T> {
    type Value = V;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        self.0.get(self.2.prefixed(&self.1, name))
    }

    fn remove(&self, name: Identifier) -> Option<Self::Value> {
        self.0.remove(self.2.prefixed(&self.1, name))
    }

    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        self.0.insert(self.2.prefixed(&self.1, name), value)
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn contains_key(&self, name: Identifier) -> bool {
        self.0.contains_key(self.2.prefixed(&self.1, name))
    }

    fn keys(&self) -> Vec<Identifier> {
        self.0
            .keys()
            .into_iter()
            .filter_map(|key| self.2.unprefixed(&self.1, key))
            .collect()
    }

    fn ordered_keys(&self) -> Vec<Identifier> {
        self.0
            .ordered_keys()
            .into_iter()
            .filter_map(|key| self.2.unprefixed(&self.1, key))
            .collect()
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        unimplemented!()
    }
}

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> MapView for PrefixedMapView<V, T> {
    type Value = V;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        self.2
            .unprefixed(&self.1, name)
            .and_then(|name| self.0.get(name))
    }

    fn remove(&self, name: Identifier) -> Option<Self::Value> {
        self.2
            .unprefixed(&self.1, name)
            .and_then(|name| self.0.remove(name))
    }

    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        self.2
            .unprefixed(&self.1, name)
            .and_then(|name| self.0.insert(name, value))
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn contains_key(&self, name: Identifier) -> bool {
        self.2
            .unprefixed(&self.1, name)
            .is_some_and(|name| self.0.contains_key(name))
    }

    fn keys(&self) -> Vec<Identifier> {
        self.0
            .keys()
            .into_iter()
            .map(|key| self.2.prefixed(&self.1, key))
            .collect()
    }

    fn ordered_keys(&self) -> Vec<Identifier> {
        self.0
            .ordered_keys()
            .into_iter()
            .map(|key| self.2.prefixed(&self.1, key))
            .collect()
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        unimplemented!()
    }
}

/// A mostly-unmodifiable view of a map that only allows certain keys to be
/// accessed.
///
/// Whether or not the underlying map contains keys that aren't allowed, this
/// view will behave as though it doesn't contain them.
///
/// The underlying map's values may change independently of this view, but its
/// set of keys may not.
///
/// This is unmodifiable *except for the [remove] method*, which is used for
/// `@used with` to mark configured variables as used.
#[derive(Debug, Clone)]
pub(crate) struct LimitedMapView<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> {
    map: T,
    keys: FxIndexSet<Identifier>,
    key_order: LimitedKeyOrder,
}

/// Where a [`LimitedMapView`]'s declaration order comes from.
#[derive(Debug, Clone, Copy)]
enum LimitedKeyOrder {
    /// `show`: the clause's order, already the order of `keys`.
    Safelist,
    /// `hide`: the underlying map's order, filtered to `keys`.
    Underlying,
}

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> LimitedMapView<V, T> {
    /// Keys keep the safelist's order (the order of the `show` clause), as
    /// dart-sass's `Set.intersection` does.
    pub fn safelist(map: T, keys: &FxIndexSet<Identifier>) -> Self {
        let keys = keys
            .iter()
            .copied()
            .filter(|key| map.contains_key(*key))
            .collect();

        Self {
            map,
            keys,
            key_order: LimitedKeyOrder::Safelist,
        }
    }

    pub fn blocklist(map: T, blocklist: &FxHashSet<Identifier>) -> Self {
        let keys = map
            .keys()
            .into_iter()
            .filter(|key| !blocklist.contains(key))
            .collect();

        Self {
            map,
            keys,
            key_order: LimitedKeyOrder::Underlying,
        }
    }
}

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> MapView for LimitedMapView<V, T> {
    type Value = V;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        if !self.keys.contains(&name) {
            return None;
        }

        self.map.get(name)
    }

    fn remove(&self, name: Identifier) -> Option<Self::Value> {
        if !self.keys.contains(&name) {
            return None;
        }

        self.map.remove(name)
    }

    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        if !self.keys.contains(&name) {
            return None;
        }

        self.map.insert(name, value)
    }

    fn len(&self) -> usize {
        self.keys.len()
    }

    fn contains_key(&self, name: Identifier) -> bool {
        if !self.keys.contains(&name) {
            return false;
        }

        self.map.contains_key(name)
    }

    fn keys(&self) -> Vec<Identifier> {
        self.keys.iter().copied().collect()
    }

    fn ordered_keys(&self) -> Vec<Identifier> {
        match self.key_order {
            LimitedKeyOrder::Safelist => self.keys(),
            LimitedKeyOrder::Underlying => self
                .map
                .ordered_keys()
                .into_iter()
                .filter(|key| self.keys.contains(key))
                .collect(),
        }
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        unimplemented!()
    }
}

/// A view over several forwarded module maps, resolved in reverse order so
/// that later entries (and ultimately the local module, always last) shadow
/// earlier ones.
///
/// The key SET of a `MergedMapView` is frozen once constructed: `insert`
/// only ever overwrites the value for a key that already exists in one of
/// the wrapped submaps (it panics otherwise, see below), and `remove` is
/// never called on this type (module members can't be removed through it —
/// `@use ... with` configuration removal goes through a separate
/// `Configuration` map, not through `ModuleScope`'s `MapView`s). This makes
/// it safe to cache a name -> submap-index lookup table with no
/// invalidation logic: the table is built once, lazily, on first use.
#[derive(Debug)]
pub(crate) struct MergedMapView<V: fmt::Debug + Clone> {
    maps: Vec<Rc<dyn MapView<Value = V>>>,
    unique_keys: FxHashSet<Identifier>,
    /// name -> index into `maps`, built lazily in forward iteration order
    /// (last writer wins) so it agrees with `.iter().rev().find_map(..)`.
    index: RefCell<Option<FxHashMap<Identifier, usize>>>,
}

impl<V: fmt::Debug + Clone> MergedMapView<V> {
    pub fn new(maps: Vec<Rc<dyn MapView<Value = V>>>) -> Self {
        let unique_keys: FxHashSet<Identifier> =
            maps.iter().fold(FxHashSet::default(), |mut keys, map| {
                keys.extend(&map.keys());
                keys
            });

        Self {
            maps,
            unique_keys,
            index: RefCell::new(None),
        }
    }

    fn submap_index(&self, name: Identifier) -> Option<usize> {
        if self.index.borrow().is_none() {
            let mut built = FxHashMap::default();
            for (idx, map) in self.maps.iter().enumerate() {
                for key in map.keys() {
                    built.insert(key, idx);
                }
            }
            *self.index.borrow_mut() = Some(built);
        }

        self.index.borrow().as_ref().unwrap().get(&name).copied()
    }
}

impl<V: fmt::Debug + Clone> MapView for MergedMapView<V> {
    type Value = V;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        let idx = self.submap_index(name)?;
        self.maps[idx].get(name)
    }

    fn remove(&self, _name: Identifier) -> Option<Self::Value> {
        unimplemented!()
    }

    fn len(&self) -> usize {
        self.unique_keys.len()
    }

    fn contains_key(&self, name: Identifier) -> bool {
        self.submap_index(name).is_some()
    }

    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        if let Some(idx) = self.submap_index(name) {
            return self.maps[idx].insert(name, value);
        }

        unreachable!("New entries may not be added to MergedMapView")
    }

    fn keys(&self) -> Vec<Identifier> {
        self.unique_keys.iter().copied().collect()
    }

    /// First-occurrence order across `maps`, matching dart-sass's
    /// `MergedMapView`, whose `LinkedHashMap` keeps a key where it was first
    /// set even when a later map shadows its value.
    fn ordered_keys(&self) -> Vec<Identifier> {
        let mut seen = FxHashSet::default();
        let mut keys = Vec::with_capacity(self.unique_keys.len());
        for map in &self.maps {
            for key in map.ordered_keys() {
                if seen.insert(key) {
                    keys.push(key);
                }
            }
        }
        keys
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        self.ordered_keys()
            .into_iter()
            .map(|name| (name, self.get(name).unwrap()))
            .collect()
    }
}

#[cfg(test)]
mod merged_map_view_tests {
    use super::*;

    fn stub(entries: &[(&str, i32)]) -> Rc<dyn MapView<Value = i32>> {
        let map: ScopeMap<i32> = entries
            .iter()
            .map(|(k, v)| (Identifier::from(*k), *v))
            .collect();
        Rc::new(BaseMapView(Rc::new(RefCell::new(map))))
    }

    #[test]
    fn precedence_matches_reverse_scan() {
        // Two stub maps sharing a key: the later map in the vec (index 1)
        // must win, matching `.iter().rev().find_map(..)` on the old path.
        let first = stub(&[("shared", 1), ("only-first", 10)]);
        let second = stub(&[("shared", 2), ("only-second", 20)]);

        let merged = MergedMapView::new(vec![first, second]);

        assert_eq!(merged.get(Identifier::from("shared")), Some(2));
        assert_eq!(merged.get(Identifier::from("only-first")), Some(10));
        assert_eq!(merged.get(Identifier::from("only-second")), Some(20));
        assert_eq!(merged.get(Identifier::from("missing")), None);
    }

    #[test]
    fn contains_key_matches_get() {
        let first = stub(&[("shared", 1)]);
        let second = stub(&[("shared", 2), ("only-second", 20)]);

        let merged = MergedMapView::new(vec![first, second]);

        assert!(merged.contains_key(Identifier::from("shared")));
        assert!(merged.contains_key(Identifier::from("only-second")));
        assert!(!merged.contains_key(Identifier::from("missing")));
    }

    #[test]
    fn live_value_mutation_through_submap_is_visible() {
        let first = stub(&[("only-first", 10)]);
        let second = stub(&[("shared", 2)]);

        let merged = MergedMapView::new(vec![Rc::clone(&first), Rc::clone(&second)]);

        // Build the index via a first get, then mutate the winning submap
        // directly (as `MergedMapView::insert` does) and confirm the change
        // is visible through the already-built index.
        assert_eq!(merged.get(Identifier::from("shared")), Some(2));
        assert_eq!(second.insert(Identifier::from("shared"), 99), Some(2));
        assert_eq!(merged.get(Identifier::from("shared")), Some(99));
    }

    #[test]
    fn insert_overwrites_existing_key_via_index() {
        let first = stub(&[("only-first", 10)]);
        let second = stub(&[("shared", 2)]);

        let merged = MergedMapView::new(vec![first, second]);

        assert_eq!(merged.insert(Identifier::from("shared"), 42), Some(2));
        assert_eq!(merged.get(Identifier::from("shared")), Some(42));
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PublicMemberMapView<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone>(pub T);

impl<V: fmt::Debug + Clone, T: MapView<Value = V> + Clone> MapView for PublicMemberMapView<V, T> {
    type Value = V;
    fn get(&self, name: Identifier) -> Option<Self::Value> {
        if !name.is_public() {
            return None;
        }

        self.0.get(name)
    }

    fn remove(&self, name: Identifier) -> Option<Self::Value> {
        if !name.is_public() {
            return None;
        }

        self.0.remove(name)
    }

    fn insert(&self, name: Identifier, value: Self::Value) -> Option<Self::Value> {
        if !name.is_public() {
            return None;
        }

        self.0.insert(name, value)
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn contains_key(&self, name: Identifier) -> bool {
        if !name.is_public() {
            return false;
        }

        self.0.contains_key(name)
    }

    fn keys(&self) -> Vec<Identifier> {
        self.0
            .keys()
            .iter()
            .copied()
            .filter(Identifier::is_public)
            .collect()
    }

    fn ordered_keys(&self) -> Vec<Identifier> {
        self.0
            .ordered_keys()
            .into_iter()
            .filter(Identifier::is_public)
            .collect()
    }

    fn iter(&self) -> Vec<(Identifier, Self::Value)> {
        self.0
            .iter()
            .into_iter()
            .filter(|(name, _)| Identifier::is_public(name))
            .collect()
    }
}

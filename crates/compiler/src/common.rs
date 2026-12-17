use std::{
    fmt::{self, Display, Write},
    mem,
};

use crate::interner::InternedString;

/// Insertion-ordered map for scope members (variables, mixins, functions) and
/// module configuration.
///
/// Dart-sass backs these with `LinkedHashMap`s, so member enumeration such as
/// `meta.module-variables()` reports declaration order. That order must never
/// depend on interned-identifier IDs, which shift with unrelated parsing and
/// evaluation.
///
/// Lookups are the hot path (every variable read goes through one), and
/// enumeration is rare. Most maps are small: a callable's scope holds its
/// parameters and a few locals, and a control-flow block's scope holds its
/// loop variables. Up to [`SCOPE_MAP_INLINE`] entries live in parallel key
/// and value vectors, in insertion order, and a lookup is a linear scan over
/// the 4-byte keys, which is cheaper than hashing and costs nothing to clear.
/// A map that outgrows that moves every entry into a hash map that stamps
/// each entry with an insertion sequence number (instead of using `IndexMap`,
/// whose extra indirection per lookup measured ~3.5% of Bootstrap's
/// instructions); ordered enumeration then sorts by the stamp. Overwriting a
/// key keeps its position, and removing then re-inserting a key moves it to
/// the end, matching `LinkedHashMap`.
///
/// Only one representation is active. A known large frame can start hashed
/// even when empty. Clearing returns to the small representation and keeps
/// both allocations for the next caller.
#[derive(Debug, Clone)]
pub(crate) struct ScopeMap<V> {
    keys: Vec<Identifier>,
    values: Vec<V>,
    hashed: rustc_hash::FxHashMap<Identifier, (u32, V)>,
    next_seq: u32,
    use_hash: bool,
}

/// How many entries a [`ScopeMap`] holds before it moves them into a hash map.
const SCOPE_MAP_INLINE: usize = 8;

impl<V> Default for ScopeMap<V> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            values: Vec::new(),
            hashed: rustc_hash::FxHashMap::default(),
            next_seq: 0,
            use_hash: false,
        }
    }
}

impl<V> ScopeMap<V> {
    #[inline]
    pub(crate) fn prepare_for_bindings(&mut self, count: usize) {
        debug_assert_eq!(self.len(), 0);
        if count > SCOPE_MAP_INLINE {
            self.hashed.reserve(count);
            self.use_hash = true;
        }
    }

    #[inline]
    fn position(&self, name: &Identifier) -> Option<usize> {
        self.keys.iter().position(|key| key == name)
    }

    #[inline]
    pub fn get(&self, name: &Identifier) -> Option<&V> {
        if self.use_hash {
            return self.hashed.get(name).map(|(_, value)| value);
        }
        self.position(name).map(|idx| &self.values[idx])
    }

    #[inline]
    pub fn contains_key(&self, name: &Identifier) -> bool {
        if self.use_hash {
            return self.hashed.contains_key(name);
        }
        self.position(name).is_some()
    }

    /// Insert or overwrite. An existing key keeps its position.
    #[inline]
    pub fn insert(&mut self, name: Identifier, value: V) -> Option<V> {
        if !self.use_hash {
            if let Some(idx) = self.position(&name) {
                return Some(mem::replace(&mut self.values[idx], value));
            }
            if self.keys.len() < SCOPE_MAP_INLINE {
                self.keys.push(name);
                self.values.push(value);
                return None;
            }
            self.move_to_hashed();
        }

        match self.hashed.entry(name) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                Some(mem::replace(&mut entry.get_mut().1, value))
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((self.next_seq, value));
                self.next_seq += 1;
                None
            }
        }
    }

    /// Moves the inline entries into `hashed`, stamped in their current order.
    #[cold]
    #[inline(never)]
    fn move_to_hashed(&mut self) {
        debug_assert!(self.hashed.is_empty());
        self.use_hash = true;
        self.hashed.reserve(self.keys.len() + 1);
        for (seq, (name, value)) in self.keys.drain(..).zip(self.values.drain(..)).enumerate() {
            self.hashed.insert(name, (seq as u32, value));
        }
        self.next_seq = self.hashed.len() as u32;
    }

    pub fn remove(&mut self, name: &Identifier) -> Option<V> {
        if self.use_hash {
            return self.hashed.remove(name).map(|(_, value)| value);
        }
        let idx = self.position(name)?;
        self.keys.remove(idx);
        Some(self.values.remove(idx))
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.keys.len() + self.hashed.len()
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.values.clear();
        self.hashed.clear();
        self.next_seq = 0;
        self.use_hash = false;
    }

    /// Values in arbitrary order, for mutation that doesn't observe order.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.values
            .iter_mut()
            .chain(self.hashed.values_mut().map(|(_, value)| value))
    }

    /// Entries in insertion order. Allocates (and, once hashed, sorts); not
    /// for hot paths.
    pub fn iter(&self) -> impl Iterator<Item = (&Identifier, &V)> {
        let ordered: Vec<(&Identifier, &V)> = if self.use_hash {
            let mut stamped: Vec<_> = self
                .hashed
                .iter()
                .map(|(name, (seq, value))| (*seq, name, value))
                .collect();
            stamped.sort_unstable_by_key(|(seq, ..)| *seq);
            stamped
                .into_iter()
                .map(|(_, name, value)| (name, value))
                .collect()
        } else {
            self.keys.iter().zip(self.values.iter()).collect()
        };
        ordered.into_iter()
    }

    /// Keys in insertion order. Allocates; not for hot paths.
    pub fn keys(&self) -> impl Iterator<Item = &Identifier> {
        self.iter().map(|(name, _)| name)
    }

    /// Keys in arbitrary order, for membership and set building.
    #[inline]
    pub fn keys_unordered(&self) -> impl Iterator<Item = &Identifier> {
        self.keys.iter().chain(self.hashed.keys())
    }
}

impl<V> std::ops::Index<&Identifier> for ScopeMap<V> {
    type Output = V;

    fn index(&self, name: &Identifier) -> &V {
        self.get(name).expect("ScopeMap: no entry for key")
    }
}

impl<V> FromIterator<(Identifier, V)> for ScopeMap<V> {
    fn from_iter<I: IntoIterator<Item = (Identifier, V)>>(iter: I) -> Self {
        let mut map = Self::default();
        for (name, value) in iter {
            map.insert(name, value);
        }
        map
    }
}

/// Insertion-ordered set, for the same reason as [`ScopeMap`].
pub(crate) type FxIndexSet<T> = indexmap::IndexSet<T, rustc_hash::FxBuildHasher>;

/// Small insertion-ordered map keyed by [`Identifier`] (named/keyword-argument
/// maps: `ArgumentInvocation::named`, `ArgumentResult::named`,
/// `ArgList::keywords`). These maps are almost always tiny (a handful of
/// entries at most), where a hash table's extra allocation (entries + index)
/// costs more than a linear scan saves -- measured as a consistent ~1-3%
/// instructions-retired regression on USWDS/Bootstrap versus a plain
/// `Vec`-backed scan. Named-argument lookups are keyed on the argument's
/// parameter name, whose identifier equality is a cheap interned-id compare,
/// so `contains_key`/`get`/`insert` staying O(n) is a non-issue at these
/// sizes.
#[derive(Debug, Clone)]
pub struct SmallOrderedMap<K, V> {
    entries: Vec<(K, V)>,
}

impl<K, V> Default for SmallOrderedMap<K, V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<K: PartialEq + Copy, V> SmallOrderedMap<K, V> {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Insert a key/value pair. If the key already exists, its value is
    /// replaced in place (position preserved); otherwise the pair is appended.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some((_, existing)) = self.entries.iter_mut().find(|(k, _)| *k == key) {
            Some(mem::replace(existing, value))
        } else {
            self.entries.push((key, value));
            None
        }
    }

    /// Remove a key/value pair, preserving the relative order of the
    /// remaining entries (mirrors `IndexMap::shift_remove`).
    pub fn shift_remove(&mut self, key: &K) -> Option<V> {
        let idx = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(idx).1)
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.iter().map(|(k, _)| k)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }
}

impl<'a, K, V> IntoIterator for &'a SmallOrderedMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::iter::Map<std::slice::Iter<'a, (K, V)>, fn(&'a (K, V)) -> (&'a K, &'a V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter().map(|(k, v)| (k, v))
    }
}

impl<K, V> IntoIterator for SmallOrderedMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<(K, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

/// Read-only interface shared by [`SmallOrderedMap`] (used by
/// `ArgumentResult::named`, a runtime, mutable map) and a plain
/// `[(K, V)]` slice (used by `ArgumentInvocation::named`, an immutable
/// arena slice -- see Plan 091 / todo #276), so callers like
/// [`ArgumentDeclaration::verify`](crate::ast::ArgumentDeclaration::verify)
/// can accept either kind of "named arguments" container without caring
/// which backing storage the caller has. Iteration order matches
/// insertion order for both (dart `LinkedHashMap` parity).
pub trait NamedArgsView<K, V> {
    fn contains_key(&self, key: &K) -> bool;
    fn get(&self, key: &K) -> Option<&V>;
    fn is_empty(&self) -> bool;
    fn len(&self) -> usize;
    fn keys<'s>(&'s self) -> impl Iterator<Item = &'s K>
    where
        K: 's;
}

impl<K: PartialEq + Copy, V> NamedArgsView<K, V> for SmallOrderedMap<K, V> {
    fn contains_key(&self, key: &K) -> bool {
        SmallOrderedMap::contains_key(self, key)
    }

    fn get(&self, key: &K) -> Option<&V> {
        SmallOrderedMap::get(self, key)
    }

    fn is_empty(&self) -> bool {
        SmallOrderedMap::is_empty(self)
    }

    fn len(&self) -> usize {
        SmallOrderedMap::len(self)
    }

    fn keys<'s>(&'s self) -> impl Iterator<Item = &'s K>
    where
        K: 's,
    {
        SmallOrderedMap::keys(self)
    }
}

impl<K: PartialEq, V> NamedArgsView<K, V> for [(K, V)] {
    fn contains_key(&self, key: &K) -> bool {
        self.iter().any(|(k, _)| k == key)
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn is_empty(&self) -> bool {
        <[(K, V)]>::is_empty(self)
    }

    fn len(&self) -> usize {
        <[(K, V)]>::len(self)
    }

    fn keys<'s>(&'s self) -> impl Iterator<Item = &'s K>
    where
        K: 's,
    {
        self.iter().map(|(k, _)| k)
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum UnaryOp {
    Plus,
    Neg,
    Div,
    Not,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum BinaryOp {
    SingleEq,
    Equal,
    NotEqual,
    GreaterThan,
    GreaterThanEqual,
    LessThan,
    LessThanEqual,
    Plus,
    Minus,
    Mul,
    Div,
    Rem,
    And,
    Or,
}

impl BinaryOp {
    pub fn precedence(self) -> u8 {
        match self {
            Self::SingleEq => 0,
            Self::Or => 1,
            Self::And => 2,
            Self::Equal | Self::NotEqual => 3,
            Self::GreaterThan | Self::GreaterThanEqual | Self::LessThan | Self::LessThanEqual => 4,
            Self::Plus | Self::Minus => 5,
            Self::Mul | Self::Div | Self::Rem => 6,
        }
    }
}

impl BinaryOp {
    pub fn as_bytes(self) -> &'static [u8] {
        match self {
            BinaryOp::SingleEq => b"=",
            BinaryOp::Equal => b"==",
            BinaryOp::NotEqual => b"!=",
            BinaryOp::GreaterThanEqual => b">=",
            BinaryOp::LessThanEqual => b"<=",
            BinaryOp::GreaterThan => b">",
            BinaryOp::LessThan => b"<",
            BinaryOp::Plus => b"+",
            BinaryOp::Minus => b"-",
            BinaryOp::Mul => b"*",
            BinaryOp::Div => b"/",
            BinaryOp::Rem => b"%",
            BinaryOp::And => b"and",
            BinaryOp::Or => b"or",
        }
    }
}

impl Display for BinaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BinaryOp::SingleEq => write!(f, "="),
            BinaryOp::Equal => write!(f, "=="),
            BinaryOp::NotEqual => write!(f, "!="),
            BinaryOp::GreaterThanEqual => write!(f, ">="),
            BinaryOp::LessThanEqual => write!(f, "<="),
            BinaryOp::GreaterThan => write!(f, ">"),
            BinaryOp::LessThan => write!(f, "<"),
            BinaryOp::Plus => write!(f, "+"),
            BinaryOp::Minus => write!(f, "-"),
            BinaryOp::Mul => write!(f, "*"),
            BinaryOp::Div => write!(f, "/"),
            BinaryOp::Rem => write!(f, "%"),
            BinaryOp::And => write!(f, "and"),
            BinaryOp::Or => write!(f, "or"),
        }
    }
}

/// Strings can either have quotes or not
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum QuoteKind {
    Quoted,
    None,
}

impl Display for QuoteKind {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Quoted => f.write_char('"'),
            Self::None => Ok(()),
        }
    }
}

/// Lists can either be bracketed or not
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Brackets {
    None,
    Bracketed,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ListSeparator {
    Space,
    Comma,
    Slash,
    Undecided,
}

impl ListSeparator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Space | Self::Undecided => " ",
            Self::Comma => ", ",
            Self::Slash => " / ",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Space | Self::Undecided => "space",
            Self::Comma => "comma",
            Self::Slash => "slash",
        }
    }
}

/// An interned Sass name. Ordinary identifiers, including explicit keyword
/// arguments, normalize underscores to hyphens when converted with `From`.
///
/// Use [`Identifier::verbatim`] when the spelling must be preserved.
#[derive(Clone, Eq, PartialEq, Hash, PartialOrd, Ord, Copy)]
pub struct Identifier(InternedString);

impl fmt::Debug for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Identifier")
            .field(&self.0.to_string())
            .finish()
    }
}

impl Identifier {
    fn from_str(s: &str) -> Self {
        if s.contains('_') {
            Identifier(InternedString::get_or_intern(s.replace('_', "-")))
        } else {
            Identifier(InternedString::get_or_intern(s))
        }
    }

    /// Preserve underscores in names that distinguish them from hyphens,
    /// such as module namespaces and string keys in splatted maps.
    pub fn verbatim(s: &str) -> Self {
        Identifier(InternedString::get_or_intern(s))
    }

    pub fn is_public(&self) -> bool {
        self.with_str(|s| !s.starts_with('-'))
    }

    /// Read the identifier on its originating thread without copying it.
    /// Use `to_string()` instead if you need to intern names inside the callback.
    ///
    /// # Panics
    /// Panics if the callback interns another string while the table is borrowed.
    pub fn with_str<R>(self, f: impl FnOnce(&str) -> R) -> R {
        self.0.with_str(f)
    }

    pub(crate) fn strip_prefix(self, prefix: &str) -> Option<Self> {
        // Release the table borrow before interning the normalized suffix.
        let suffix =
            self.with_str(|s| s.strip_prefix(prefix).map(compact_str::CompactString::new))?;
        Some(Self::from_str(&suffix))
    }
}

impl From<String> for Identifier {
    fn from(s: String) -> Identifier {
        Self::from_str(&s)
    }
}

impl From<&String> for Identifier {
    fn from(s: &String) -> Identifier {
        Self::from_str(s)
    }
}

impl From<&str> for Identifier {
    fn from(s: &str) -> Identifier {
        Self::from_str(s)
    }
}

impl Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Returns `name` without a vendor prefix.
///
/// If `name` has no vendor prefix, it's returned as-is.
pub(crate) fn unvendor(name: &str) -> &str {
    let bytes = name.as_bytes();

    if bytes.len() < 2 {
        return name;
    }

    if bytes.first() != Some(&b'-') || bytes.get(1_usize) == Some(&b'-') {
        return name;
    }

    for i in 2..bytes.len() {
        if bytes.get(i) == Some(&b'-') {
            return &name[i + 1..];
        }
    }

    name
}

#[cfg(test)]
mod identifier_tests {
    use super::Identifier;

    #[test]
    fn stripping_prefix_reinterns_normalized_suffix_after_lookup() {
        let name = Identifier::verbatim("色-long_suffix_that_exceeds_inline_capacity");
        let suffix = name.strip_prefix("色-").unwrap();
        assert_eq!(
            suffix.to_string(),
            "long-suffix-that-exceeds-inline-capacity"
        );
        assert_eq!(name.strip_prefix("other-"), None);
    }
}

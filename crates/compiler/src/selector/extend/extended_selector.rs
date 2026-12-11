use std::{
    cell::RefCell,
    collections::hash_set::{IntoIter, Iter},
    hash::{Hash, Hasher},
    ops::Deref,
    ptr,
    rc::Rc,
};

use rustc_hash::FxHashSet;

use crate::selector::{ComplexSelectorComponent, Selector, SelectorList, SimpleSelector};

#[derive(Debug, Clone)]
pub(crate) struct ExtendedSelector(Rc<RefCell<SelectorList>>);

/// Identity, like dart-sass's `ModifiableBox`: two style rules with equal
/// selector lists are still two entries. Equality must agree with the
/// pointer hash below. When it compared values, two equal lists whose
/// addresses happened to collide in a hash set were treated as one, and the
/// second rule silently missed later `@extend`s.
impl PartialEq for ExtendedSelector {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ExtendedSelector {}

impl Hash for ExtendedSelector {
    fn hash<H: Hasher>(&self, state: &mut H) {
        ptr::hash(&*self.0, state);
    }
}

impl ExtendedSelector {
    pub fn new(selector: SelectorList) -> Self {
        Self(Rc::new(RefCell::new(selector)))
    }

    pub fn is_invisible(&self) -> bool {
        (*self.0).borrow().is_invisible()
    }

    pub fn is_invisible_or_bogus(&self) -> bool {
        (*self.0).borrow().is_invisible_or_bogus()
    }

    /// Whether this selector contains a placeholder that may become visible
    /// after a later `@extend`. Used while constructing the CSS tree: a
    /// nested at-rule whose wrapper has only a placeholder selector is not
    /// currently emit-visible, but it is still a structural sibling for the
    /// parent-copy decision if that placeholder will be extended.
    pub fn contains_placeholder(&self) -> bool {
        self.0.borrow().components.iter().any(|complex| {
            complex.components.iter().any(|component| match component {
                ComplexSelectorComponent::Compound(compound) => compound
                    .components
                    .iter()
                    .any(|simple| matches!(simple, SimpleSelector::Placeholder(..))),
                ComplexSelectorComponent::Combinator(..) => false,
            })
        })
    }

    pub fn into_selector(self) -> Selector {
        Selector(match Rc::try_unwrap(self.0) {
            Ok(v) => v.into_inner(),
            Err(v) => v.borrow().clone(),
        })
    }

    pub fn as_selector_list(&self) -> impl Deref<Target = SelectorList> + '_ {
        self.0.borrow()
    }

    pub fn set_inner(&self, selector: SelectorList) {
        self.0.replace(selector);
    }

    /// Returns a stable pointer identifier for this ExtendedSelector's Rc.
    /// Used to build mappings between original and cloned selectors.
    pub fn rc_ptr(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
}

/// There is the potential for danger here by modifying the hash
/// through `RefCell`, but I haven't come up with a good solution
/// for this yet (we can't just use a `Vec` because linear insert)
/// is too big of a penalty
///
/// In practice, I have yet to find a test case that can demonstrate
/// an issue with storing a `RefCell`.
#[derive(Clone, Debug)]
pub(crate) struct SelectorHashSet(FxHashSet<ExtendedSelector>);

impl SelectorHashSet {
    pub fn new() -> Self {
        Self(FxHashSet::default())
    }

    pub fn insert(&mut self, selector: ExtendedSelector) {
        self.0.insert(selector);
    }

    pub fn iter(&self) -> Iter<'_, ExtendedSelector> {
        self.0.iter()
    }
}

impl IntoIterator for SelectorHashSet {
    type Item = ExtendedSelector;
    type IntoIter = IntoIter<ExtendedSelector>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

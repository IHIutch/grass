//! Reuses the result of a Sass function when nothing it depends on has
//! changed.
//!
//! No function is proven pure in advance. The first time a function runs with
//! some arguments, a [`Tracker`] records every name it looks up outside its
//! own scope and whether it did anything observable, such as printing a
//! warning or assigning a global. If it did nothing observable, its result is
//! kept, and a later call with the same arguments reuses it as long as none of
//! those names has been written since.
//!
//! **A dependency or effect that isn't reported here produces wrong CSS.** Any
//! code that reads evaluator state on behalf of an expression must call
//! [`Tracker::read`], and anything observable must call [`Tracker::effect`].

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rustc_hash::FxHashMap;

use crate::common::Identifier;

/// Records what running functions depend on. Shared by every environment of
/// one compile.
///
/// Names stand for variables, functions and mixins of any module alike: a
/// write to `$x` in one module also outdates results that read a function
/// named `x` in another. That costs a needless call now and then, and means no
/// lookup has to work out which declaration it resolved to.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    /// How many recordings are open, one inside the other.
    recording: Cell<u32>,
    /// Counts observable actions. A recording during which this moved cannot
    /// be reused.
    effects: Cell<u64>,
    /// Counts writes, so that a result can tell whether anything at all has
    /// been written since it was kept.
    epoch: Cell<u64>,
    /// The epoch at which an environment last gained modules, which can change
    /// what any name resolves to.
    modules_epoch: Cell<u64>,
    names: RefCell<Names>,
}

#[derive(Debug, Default)]
struct Names {
    states: FxHashMap<Identifier, NameState>,
    /// Every name read by each open recording, outermost recording first,
    /// without repeats inside one recording. Each comes with the position of
    /// the same name in an enclosing recording, or [`NOT_READ`].
    reads: Vec<(Identifier, u32)>,
    /// Where the innermost recording's names start in `reads`.
    start: u32,
    /// The prefixes of this compile's `@forward ... as prefix-*` rules.
    prefixes: Vec<String>,
}

#[derive(Debug)]
struct NameState {
    /// The epoch of the last write, or 0.
    written: u64,
    /// The last position of the name in [`Names::reads`], or [`NOT_READ`].
    read_at: u32,
}

const NOT_READ: u32 = u32::MAX;

impl Default for NameState {
    fn default() -> Self {
        Self {
            written: 0,
            read_at: NOT_READ,
        }
    }
}

impl Tracker {
    #[inline]
    pub fn is_recording(&self) -> bool {
        self.recording.get() != 0
    }

    /// Reports that `name` was looked up outside the running function's own
    /// scopes, whether or not it was found.
    #[inline]
    pub fn read(&self, name: Identifier) {
        if self.is_recording() {
            self.names.borrow_mut().read(name);
        }
    }

    /// Reports that a variable, function or mixin visible outside the running
    /// callable was declared or assigned.
    pub fn wrote(&self, name: Identifier) {
        let epoch = self.next_epoch();
        self.names.borrow_mut().wrote(name, epoch);
    }

    /// Reports that an environment gained modules whose members need no
    /// namespace.
    pub fn modules_changed(&self) {
        let epoch = self.next_epoch();
        self.modules_epoch.set(epoch);
    }

    /// Reports that members of one module are now also known by names starting
    /// with `prefix`.
    pub fn members_prefixed(&self, prefix: &str) {
        let prefixes = &mut self.names.borrow_mut().prefixes;
        if !prefix.is_empty() && !prefixes.iter().any(|known| known == prefix) {
            prefixes.push(prefix.to_owned());
        }
    }

    /// Reports something that has to happen on every call: output, a write, or
    /// a result that depends on something [`Self::read`] cannot name.
    #[inline]
    pub fn effect(&self) {
        self.effects.set(self.effects.get() + 1);
    }

    fn next_epoch(&self) -> u64 {
        self.effect();
        let epoch = self.epoch.get() + 1;
        self.epoch.set(epoch);
        epoch
    }
}

impl Names {
    fn read(&mut self, name: Identifier) {
        let state = self.states.entry(name).or_default();
        if state.read_at != NOT_READ && state.read_at >= self.start {
            return;
        }
        let position = self.reads.len() as u32;
        self.reads.push((name, state.read_at));
        state.read_at = position;
        self.for_each_unprefixed(name, Self::read);
    }

    fn wrote(&mut self, name: Identifier, epoch: u64) {
        self.states.entry(name).or_default().written = epoch;
        self.for_each_unprefixed(name, |names, inner| names.wrote(inner, epoch));
    }

    /// Calls `f` for what `name` might be called inside the module that
    /// defines it. `fwd.$p-x` and that module's own `$x` can be one variable,
    /// so both count as read or written along with the longer name.
    #[inline]
    fn for_each_unprefixed(&mut self, name: Identifier, mut f: impl FnMut(&mut Self, Identifier)) {
        for index in 0..self.prefixes.len() {
            if let Some(inner) = name.strip_prefix(&self.prefixes[index]) {
                f(self, inner);
            }
        }
    }
}

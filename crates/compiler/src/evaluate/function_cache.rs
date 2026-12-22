//! Reuses the result of a Sass function when nothing it depends on has
//! changed.
//!
//! No function is proven pure in advance. The first time a function runs with
//! some arguments, a [`Tracker`] records every name it looks up outside its
//! own scope and whether it did anything observable, such as printing a
//! warning or assigning a global. If it did nothing observable, its result is
//! kept, and a later call with the same arguments reuses it as long as none of
//! those names has been written since, no environment has gained modules that
//! could change what they mean, and the call is no closer to the recursion
//! limit than the result allows. Functions that rarely repeat a call stop
//! being cached (see [`TRIAL_LOOKUPS`] and the constants after it).
//!
//! **A dependency, write or effect that isn't reported here produces wrong
//! CSS.** Code that runs on behalf of an expression must report
//!
//! - every variable, function or mixin it looks up: [`Tracker::read`];
//! - every one it declares or assigns: [`Tracker::wrote`];
//! - modules that an `@import` makes visible: [`Tracker::modules_changed`];
//! - a prefix that `@forward` gives members: [`Tracker::members_prefixed`];
//! - anything else it does that can be observed, or reads that can change:
//!   [`Tracker::effect`].
//!
//! `@use ... as *` and `@forward` need no report. A function's closure keeps
//! the list of global modules it was declared with, and other files see a
//! forwarded member through an `@import`, which reports that itself, or a
//! `@use`, which comes before any function that could see the member. Reporting
//! them would outdate every result each time a file with such a rule loads.
//!
//! Three sets of tests guard this rule. `random_programs` compares the output
//! of generated programs with the cache on and off. `builtin/purity.rs` fails
//! for any builtin nobody has classified. `crates/lib/tests/function_cache.rs`
//! has one small program for each kind of report.
//!
//! When these tests were written, leaving out any one report made one of them
//! fail, except for a few reports that make no difference today. Those keep the
//! rule simple, and correct if what makes them redundant changes:
//!
//! - `function-exists()` and `mixin-exists()` with a module, `module-functions()`
//!   and `module-mixins()` read a module, which never gains functions or mixins
//!   once it is loaded.
//! - `content-exists()` is always an error inside a function, and a function
//!   can't include `load-css()`.
//! - Warnings, including those for deprecations, have an effect. The same one
//!   is only emitted once, so a second run would not repeat it. (dart-sass
//!   repeats `@warn`.)
//! - Calling a host function with a signature has an effect. Looking it up, or
//!   passing a reference to it to `call()`, has reported one already.

use std::{
    cell::{Cell, RefCell},
    num::NonZeroU32,
    rc::{Rc, Weak},
};

use codemap::Spanned;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::{
    ast::AstFunctionDecl, color::ColorFormat, common::Identifier, unit::Unit, value::Value,
};

use super::{scope::Shared, Environment};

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
    /// The names any recording has read. Writes to other names go unrecorded,
    /// as no result can depend on them.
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
            self.record_read(name);
        }
    }

    /// Kept out of the evaluator's hot lookups, which are rarely recorded.
    #[inline(never)]
    fn record_read(&self, name: Identifier) {
        self.names.borrow_mut().read(name);
    }

    /// Reports that a variable, function or mixin visible outside the running
    /// callable was declared or assigned.
    #[inline(never)]
    pub fn wrote(&self, name: Identifier) {
        let epoch = self.next_epoch();
        self.names.borrow_mut().wrote(name, epoch);
    }

    /// Reports that an `@import` made the members of forwarded modules
    /// available to an environment that functions may already have captured.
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
        if self.states.is_empty() {
            return;
        }
        if let Some(state) = self.states.get_mut(&name) {
            state.written = epoch;
        }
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

/// What a recording that had no effect depends on.
#[derive(Debug)]
struct Dependencies {
    names: Box<[Identifier]>,
    /// The epoch at which the result was last known to be up to date.
    checked: Cell<u64>,
}

impl Tracker {
    /// Whether nothing `dependencies` lists has been written since it was last
    /// checked.
    fn is_current(&self, dependencies: &Dependencies) -> bool {
        let checked = dependencies.checked.get();
        let epoch = self.epoch.get();
        if checked == epoch {
            return true;
        }
        if self.modules_epoch.get() > checked {
            return false;
        }
        let states = &self.names.borrow().states;
        let current = dependencies
            .names
            .iter()
            .all(|name| states.get(name).map_or(0, |state| state.written) <= checked);
        if current {
            dependencies.checked.set(epoch);
        }
        current
    }

    /// Reports the dependencies of a reused result, as running the function
    /// again would have.
    fn read_all(&self, dependencies: &Dependencies) {
        if self.is_recording() {
            let mut names = self.names.borrow_mut();
            for name in &dependencies.names {
                names.read(*name);
            }
        }
    }
}

/// An open recording of what one call reads and does. It closes on drop, so
/// errors and panics cannot leave it open. Whatever it read then also counts
/// for the recording around it.
#[derive(Debug)]
struct Recording {
    shared: Rc<Shared>,
    effects_before: u64,
    outer_start: u32,
}

impl Recording {
    fn open(shared: &Rc<Shared>) -> Self {
        let tracker = &shared.tracker;
        tracker.recording.set(tracker.recording.get() + 1);
        let mut names = tracker.names.borrow_mut();
        let start = names.reads.len() as u32;
        Self {
            shared: Rc::clone(shared),
            effects_before: tracker.effects.get(),
            outer_start: std::mem::replace(&mut names.start, start),
        }
    }

    /// What the call depends on, or `None` if it did something that has to
    /// happen every time.
    fn dependencies(&self) -> Option<Dependencies> {
        let tracker = &self.shared.tracker;
        if tracker.effects.get() != self.effects_before {
            return None;
        }
        let names = tracker.names.borrow();
        Some(Dependencies {
            names: names.reads[names.start as usize..]
                .iter()
                .map(|(name, _)| *name)
                .collect(),
            checked: Cell::new(tracker.epoch.get()),
        })
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let tracker = &self.shared.tracker;
        let recording = tracker.recording.get() - 1;
        tracker.recording.set(recording);

        let names = &mut *tracker.names.borrow_mut();
        let start = std::mem::replace(&mut names.start, self.outer_start);
        let mut kept = start;
        for index in start as usize..names.reads.len() {
            let (name, outer) = names.reads[index];
            let already_read = outer != NOT_READ && outer >= self.outer_start;
            let read_at = if recording == 0 || already_read {
                outer
            } else {
                names.reads[kept as usize] = (name, outer);
                kept += 1;
                kept - 1
            };
            if let Some(state) = names.states.get_mut(&name) {
                state.read_at = read_at;
            }
        }
        names.reads.truncate(kept as usize);
    }
}

/// The exact arguments and context of a call, as a sequence of words that no
/// other call of the function shares.
type Key = SmallVec<[u64; 12]>;

/// Strings longer than this are not worth copying into a key.
const MAX_KEY_STRING: usize = 96;
/// Lists longer or more deeply nested than this are told apart by identity.
const MAX_KEY_LIST: usize = 6;
const MAX_KEY_LIST_DEPTH: u32 = 2;
/// Calls with more rest arguments than this aren't cached. Every call has an
/// argument list of its own, so identity would never match.
const MAX_KEY_ARG_LIST: usize = 8;

/// A function is no longer cached once it has been looked up this often with
/// fewer than one hit in [`MIN_LOOKUPS_PER_HIT`]. Projects first set up a
/// configuration and then use it, so a valuable function can start with a long
/// run of new arguments: USWDS's `map-deep-get` has no hit in its first 512
/// calls, and Bulma's `buildVarName` 10 in its first 1,024. Both then repeat
/// most of their calls.
const TRIAL_LOOKUPS: u32 = 2048;
const MIN_LOOKUPS_PER_HIT: u32 = 8;
/// A function is no longer cached once this many calls had an effect and none
/// was a hit.
const TRIAL_EFFECTS: u32 = 8;
/// The most results kept for one function.
const MAX_RESULTS: usize = 4096;
/// A map with more entries than this is only kept once the function has been
/// seen to repeat a call. Keeping a map costs memory, and also time: the
/// program then has to copy it to extend it.
const MAX_UNPROVEN_MAP: usize = 16;

/// Keeps the address of a map's or list's contents from being used again, so
/// that a key may contain it.
///
/// A weak handle is enough, and lets go of the contents themselves. As long as
/// it exists the contents can't be changed in place either: `Rc::make_mut`
/// moves them to a new address first.
#[derive(Debug)]
#[allow(dead_code)] // Held, never read.
enum Identity {
    Map(Weak<Vec<(Spanned<Value>, Value)>>),
    List(Weak<Vec<Value>>),
}

/// Builds a [`Key`]. Each value starts with a word that says how many words
/// follow, or what decides it, so different arguments never run together into
/// the same key.
#[derive(Default)]
struct KeyBuilder {
    key: Key,
    identities: Vec<Identity>,
}

impl KeyBuilder {
    /// Adds `value`, or returns `None` if it can't be part of a key.
    fn push(&mut self, value: &Value, depth: u32) -> Option<()> {
        match value {
            Value::Null => self.key.push(0),
            Value::True => self.key.push(1),
            Value::False => self.key.push(2),
            Value::Dimension(number) => {
                if number.as_slash.is_some() {
                    return None;
                }
                self.key.push(3 | unit_code(&number.unit)? << 8);
                self.key.push(number.num.0.to_bits());
            }
            Value::String(text, quotes) => self.push_text(4 | (*quotes as u64) << 8, text)?,
            Value::Color(color) => {
                let channels = color.raw_channels();
                let components = [channels[0], channels[1], channels[2], color.raw_alpha()];
                let mut header = 5 | (color.color_space() as u64) << 8;
                for (index, component) in components.iter().enumerate() {
                    header |= u64::from(component.is_none()) << (16 + index);
                }
                self.key.push(header);
                self.key
                    .extend(components.map(|component| component.unwrap_or(0.0).to_bits()));
                match &color.format {
                    ColorFormat::Rgb => self.key.push(0),
                    ColorFormat::Hsl => self.key.push(1),
                    ColorFormat::Infer => self.key.push(2),
                    ColorFormat::Literal(text) => self.push_text(3, text)?,
                }
            }
            Value::List(items, separator, brackets) => {
                let header = (*separator as u64) << 8 | (*brackets as u64) << 16;
                if items.len() <= MAX_KEY_LIST && depth < MAX_KEY_LIST_DEPTH {
                    self.key.push(6 | header | (items.len() as u64) << 32);
                    for item in items.iter() {
                        self.push(item, depth + 1)?;
                    }
                } else {
                    let identity = Rc::downgrade(items);
                    self.key.push(7 | header);
                    self.key.push(identity.as_ptr() as u64);
                    self.identities.push(Identity::List(identity));
                }
            }
            Value::Map(map) => {
                let identity = map.downgrade();
                self.key.push(8);
                self.key.push(identity.as_ptr() as u64);
                self.identities.push(Identity::Map(identity));
            }
            Value::ArgList(list) => {
                if list.has_keywords() || list.len() > MAX_KEY_ARG_LIST {
                    return None;
                }
                self.key
                    .push(9 | (list.separator as u64) << 8 | (list.len() as u64) << 32);
                for item in &list.elems {
                    self.push(item, depth + 1)?;
                }
            }
            Value::FunctionRef(..) | Value::MixinRef(..) | Value::Calculation(..) => return None,
        }
        Some(())
    }

    fn push_text(&mut self, header: u64, text: &str) -> Option<()> {
        if text.len() > MAX_KEY_STRING {
            return None;
        }
        self.key.push(header | (text.len() as u64) << 32);
        self.key.extend(text.as_bytes().chunks(8).map(|chunk| {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            u64::from_le_bytes(word)
        }));
        Some(())
    }
}

/// A number for each unit with a name of its own, or `None` for compound and
/// unknown units.
fn unit_code(unit: &Unit) -> Option<u64> {
    Some(match unit {
        Unit::None => 0,
        Unit::Px => 1,
        Unit::Mm => 2,
        Unit::In => 3,
        Unit::Cm => 4,
        Unit::Q => 5,
        Unit::Pt => 6,
        Unit::Pc => 7,
        Unit::Em => 8,
        Unit::Rem => 9,
        Unit::Lh => 10,
        Unit::Ex => 11,
        Unit::Ch => 12,
        Unit::Cap => 13,
        Unit::Ic => 14,
        Unit::Rlh => 15,
        Unit::Vw => 16,
        Unit::Vh => 17,
        Unit::Vmin => 18,
        Unit::Vmax => 19,
        Unit::Vi => 20,
        Unit::Vb => 21,
        Unit::Deg => 22,
        Unit::Grad => 23,
        Unit::Rad => 24,
        Unit::Turn => 25,
        Unit::S => 26,
        Unit::Ms => 27,
        Unit::Hz => 28,
        Unit::Khz => 29,
        Unit::Dpi => 30,
        Unit::Dpcm => 31,
        Unit::Dppx => 32,
        Unit::Fr => 33,
        Unit::Percent => 34,
        Unit::Unknown(..) | Unit::Complex(..) => return None,
    })
}

/// Whether `value` holds a function or mixin, whose environment would then
/// live as long as the cache.
fn holds_callable(value: &Value) -> bool {
    match value {
        Value::FunctionRef(..) | Value::MixinRef(..) => true,
        Value::List(items, ..) => items.iter().any(holds_callable),
        Value::Map(map) => map
            .iter()
            .any(|(key, value)| holds_callable(&key.node) || holds_callable(value)),
        Value::ArgList(list) => {
            // Reading the keywords would mark them as used.
            list.has_keywords() || list.elems.iter().any(holds_callable)
        }
        _ => false,
    }
}

/// Which entry of [`FunctionCache::functions`] belongs to a declared function.
/// Stored on the function's own closure, which every `@function` rule creates
/// anew each time it is evaluated: one rule evaluated in two modules is two
/// functions here.
#[derive(Debug, Default)]
pub(crate) struct CacheSlot(Cell<Option<NonZeroU32>>);

/// A copy of an environment isn't the closure of the same function.
impl Clone for CacheSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// The results kept during one compile. Owned by the visitor rather than
/// shared through the scopes like [`Tracker`]: nothing a scope owns may own
/// the scope back.
#[derive(Debug, Default)]
pub(crate) struct FunctionCache {
    functions: Vec<CachedFunction>,
}

#[derive(Debug, Default)]
struct CachedFunction {
    results: FxHashMap<Box<[u64]>, KnownResult>,
    lookups: u32,
    hits: u32,
    /// Whether a call was seen whose result could have been reused, had it
    /// been kept.
    repeats: bool,
    /// Calls that ran and had an effect.
    effects: u32,
    /// Whether caching this function turned out not to be worth it.
    given_up: bool,
}

impl CachedFunction {
    /// Counts a lookup. Returns whether the function is still worth caching.
    fn count_lookup(&mut self) -> bool {
        if self.given_up {
            return false;
        }
        if self.lookups >= TRIAL_LOOKUPS && self.hits < self.lookups / MIN_LOOKUPS_PER_HIT {
            self.give_up();
            return false;
        }
        self.lookups += 1;
        true
    }

    fn count_effect(&mut self) {
        self.effects += 1;
        if self.effects >= TRIAL_EFFECTS && self.hits == 0 {
            self.give_up();
        }
    }

    fn give_up(&mut self) {
        self.given_up = true;
        self.results = FxHashMap::default();
    }
}

#[derive(Debug)]
struct KnownResult {
    /// `None` for a map that was too large to keep.
    value: Option<Value>,
    dependencies: Dependencies,
    /// How many calls deep the function went below itself.
    depth: usize,
    _identities: Vec<Identity>,
}

/// What [`FunctionCache::look_up`] found.
pub(crate) enum Lookup {
    /// The result, and how many calls deep the function went to get it.
    Known(Value, usize),
    /// The call has to run, and its result can be [kept](FunctionCache::keep).
    Unknown(Box<PendingResult>),
    /// The call has to run.
    Uncacheable,
}

/// A call whose result is about to be known.
pub(crate) struct PendingResult {
    function: usize,
    key: Key,
    identities: Vec<Identity>,
    recording: Recording,
}

impl FunctionCache {
    /// Looks for the result of calling `function`, whose arguments have just
    /// been bound in the innermost scope of `env`.
    ///
    /// `context` is everything outside of `env` that affects evaluation, and
    /// `depth_left` how many calls deep the function may go before it is an
    /// error.
    #[inline(never)]
    pub fn look_up(
        &mut self,
        function: &AstFunctionDecl<'static>,
        closure: &Environment,
        env: &Environment,
        context: u64,
        depth_left: usize,
    ) -> Lookup {
        #[cfg(test)]
        if test_support::is_off() {
            return Lookup::Uncacheable;
        }

        let tracker = env.scopes.tracker();
        let index = self.function_index(&closure.cache_slot);
        let cached = &mut self.functions[index];
        if !cached.count_lookup() {
            return Lookup::Uncacheable;
        }

        let mut builder = KeyBuilder::default();
        builder.key.push(context);
        {
            let arguments = env.scopes.innermost_variables().borrow();
            let declared = &function.arguments;
            for name in declared
                .args
                .iter()
                .map(|argument| argument.name)
                .chain(declared.rest)
            {
                let bound = arguments.get(&name);
                debug_assert!(bound.is_some(), "every parameter is bound");
                if bound.and_then(|value| builder.push(value, 0)).is_none() {
                    return Lookup::Uncacheable;
                }
            }
        }

        if let Some(result) = cached.results.get(&*builder.key) {
            if result.depth <= depth_left && tracker.is_current(&result.dependencies) {
                if let Some(value) = &result.value {
                    cached.hits += 1;
                    #[cfg(test)]
                    test_support::count_hit();
                    tracker.read_all(&result.dependencies);
                    return Lookup::Known(value.clone(), result.depth);
                }
                cached.repeats = true;
            }
        }

        Lookup::Unknown(Box::new(PendingResult {
            function: index,
            key: builder.key,
            identities: builder.identities,
            recording: Recording::open(env.scopes.shared()),
        }))
    }

    /// Keeps `value`, the result of a call that went `depth` calls deep, if
    /// the call had no effect and the result is worth its memory. An error is
    /// `None` and is never kept. Of a map that is too large for a function not
    /// yet seen to repeat a call, only the key is kept, to notice a repeat.
    #[inline(never)]
    #[allow(clippy::boxed_local)] // The caller's frame is live for every nested call.
    pub fn keep(&mut self, pending: Box<PendingResult>, value: Option<&Value>, depth: usize) {
        let PendingResult {
            function,
            key,
            identities,
            recording,
        } = *pending;
        let Some(value) = value else { return };
        let cached = &mut self.functions[function];
        let Some(dependencies) = recording.dependencies() else {
            cached.count_effect();
            return;
        };
        // The function may have been given up on while this call ran.
        if cached.given_up {
            return;
        }
        // An outdated result of the same call can still be replaced.
        if cached.results.len() >= MAX_RESULTS && !cached.results.contains_key(&*key) {
            return;
        }
        let too_large = !cached.repeats
            && matches!(value, Value::Map(map) if map.iter().len() > MAX_UNPROVEN_MAP);
        if !too_large && holds_callable(value) {
            return;
        }
        cached.results.insert(
            key.into_boxed_slice(),
            KnownResult {
                value: (!too_large).then(|| value.clone()),
                dependencies,
                depth,
                _identities: identities,
            },
        );
    }

    fn function_index(&mut self, slot: &CacheSlot) -> usize {
        if let Some(number) = slot.0.get() {
            return number.get() as usize - 1;
        }
        self.functions.push(CachedFunction::default());
        slot.0.set(NonZeroU32::new(self.functions.len() as u32));
        self.functions.len() - 1
    }
}

/// Lets tests turn the cache off and count its hits.
#[cfg(test)]
mod test_support {
    use std::cell::Cell;

    thread_local! {
        static OFF: Cell<bool> = const { Cell::new(false) };
        static HITS: Cell<u32> = const { Cell::new(0) };
    }

    pub fn is_off() -> bool {
        OFF.get()
    }

    pub fn count_hit() {
        HITS.set(HITS.get() + 1);
    }

    /// Runs `compile` and returns how many calls reused a result.
    pub fn count_hits<T>(compile: impl FnOnce() -> T) -> (T, u32) {
        HITS.set(0);
        let result = compile();
        (result, HITS.get())
    }

    /// Runs `compile`, during which every call runs its function.
    pub fn without_cache<T>(compile: impl FnOnce() -> T) -> T {
        OFF.set(true);
        let result = compile();
        OFF.set(false);
        result
    }
}

#[cfg(test)]
mod random_programs;

#[cfg(test)]
mod tests {
    use super::test_support::count_hits;
    use crate::Options;

    /// Compiles `input` and returns how many calls reused a result.
    fn hits(input: &str) -> u32 {
        let options = Options::default().quiet(true);
        let (result, hits) = count_hits(|| crate::from_string(input, &options));
        result.unwrap();
        hits
    }

    #[test]
    fn repeated_calls_reuse_the_result() {
        let functions = "$g: 1; @function f($x) { @return $x + $g; }";
        assert_eq!(hits(&format!("{functions} a {{ b: f(1); c: f(2); }}")), 0);
        assert_eq!(hits(&format!("{functions} a {{ b: f(1); c: f(1); }}")), 1);

        // Eight calls with an effect and no hit end the trial.
        let sets_global = "$g: 0; @function f($x) {
            @if $x > 0 { $g: $x !global; }
            @return $x;
        }";
        let calls = |last: u32| {
            format!(
                "{sets_global} a {{ @for $i from 1 through {last} {{ b: f($i); }}
                    b: f(0); b: f(0); }}"
            )
        };
        assert_eq!(hits(&calls(7)), 1);
        assert_eq!(hits(&calls(8)), 0);

        // So do too many calls that are all different.
        let calls = |last: u32| {
            format!("{functions} a {{ @for $i from 1 through {last} {{ b: f($i); }} b: f(1); }}")
        };
        assert_eq!(hits(&calls(2047)), 1);
        assert_eq!(hits(&calls(2048)), 0);

        // Outdated results are replaced even when no more are kept.
        let fill = |entries: u32| {
            format!(
                "{functions} a {{ @for $i from 1 through {entries} {{ b: f($i) f($i); }} }}
                $g: 2; a {{ b: f(1) f(1); }}"
            )
        };
        assert_eq!(hits(&fill(4096)), 4097);

        // A large map is only kept from the second identical call on.
        let returns_map = |entries: u32| {
            let entries: String = (0..entries).map(|key| format!("{key}: 1,")).collect();
            format!("@function f() {{ @return ({entries}); }} $a: f(); $b: f(); $c: f();")
        };
        assert_eq!(hits(&returns_map(16)), 2);
        assert_eq!(hits(&returns_map(17)), 1);
    }
}

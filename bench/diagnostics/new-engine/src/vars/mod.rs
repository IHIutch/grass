//! What names stand for: variables, functions and mixins at the top level of
//! modules, and the function results that depend on them.
//!
//! These are one layer because a result is only right while the globals it
//! read are unchanged, and because `@use` can make a name mean something else:
//! every read and every write has to pass through here. `slots` finds and
//! holds, `modules` knows who sees what, `results` remembers.

mod modules;
mod results;
mod slots;

use crate::values::*;
pub use modules::{Config, Given, Forward, NsRef, Passed, Used, VARIABLE};
use modules::Modules;
use results::Results;
pub use results::Running;
pub use slots::Member;
use slots::Slots;

pub struct Vars {
    /// Variables, by module and name, for which the program keeps what Dart
    /// Sass would remember. See `program::REMEMBERED`.
    pub remembered: Vec<(u32, u32)>,
    /// One that turns out to be missing there, so everything has to run again.
    pub forgotten: Option<(u32, u32)>,
    slots: Slots,
    results: Results,
    modules: Modules,
}

impl Vars {
    pub fn new() -> Self {
        Vars {
            remembered: Vec::new(),
            forgotten: None,
            slots: Slots::new(),
            results: Results::new(),
            modules: Modules::new(),
        }
    }

    /// The slot of a name at the top level of a module.
    #[inline]
    pub fn slot(&mut self, module: u32, member: Member, name: u32) -> u32 {
        self.slots.of(module, member, name)
    }

    /// One hash lookup, if the build asks for what names would cost.
    #[inline(always)]
    pub fn price_of_a_name(&self, name: u32) {
        if cfg!(feature = "name-lookups") {
            std::hint::black_box(self.slots.known(std::hint::black_box(0), Member::Var, name));
        }
    }

    // ---- variables ------------------------------------------------------

    /// The value of a slot. The functions running now depend on it.
    #[inline]
    pub fn read(&mut self, slot: u32) -> V {
        self.results.note_read(slot);
        self.slots.value(slot)
    }

    /// The value of a variable, which `as *` may supply. Undef if none does.
    #[inline]
    pub fn variable(&mut self, v: &Values, slot: u32) -> R<V> {
        let value = self.read(slot);
        if value.is_undef() && self.modules.any_stars() {
            return self.star_variable(v, slot);
        }
        Ok(value)
    }

    #[cold]
    fn star_variable(&mut self, v: &Values, slot: u32) -> R<V> {
        let found = self.modules.star_variable(&self.slots, v, slot)?;
        Ok(found.map_or(V::Undef, |slot| self.read(slot)))
    }

    /// The slot that `variable` reads.
    pub fn holder(&mut self, v: &Values, slot: u32) -> u32 {
        if self.slots.value(slot).is_undef() && self.modules.any_stars() {
            return self.modules.star_variable(&self.slots, v, slot).ok().flatten().unwrap_or(slot);
        }
        slot
    }

    #[inline]
    pub fn set(&mut self, slot: u32, value: V) {
        self.results.note_write(self.slots.set(slot, value));
    }

    /// The slot that an assignment to a variable sets: that of a module used
    /// with `as *` if this module has none.
    #[inline]
    pub fn assigned(&mut self, v: &Values, slot: u32) -> R<u32> {
        if self.modules.any_stars() && self.read(slot).is_undef() {
            return self.modules.star_assigned(&self.slots, v, slot);
        }
        Ok(slot)
    }

    /// Stops the compile, which has to start again with `remembered` for this
    /// variable.
    #[cold]
    pub fn must_remember<T>(&mut self, module: u32, sym: u32) -> R<T> {
        debug_assert!(!self.remembered.contains(&(module, sym)));
        self.forgotten = Some((module, sym));
        unsupported("a variable that depends on what Dart Sass remembers")
    }

    /// The same for the variable of a slot.
    #[cold]
    pub fn must_remember_slot<T>(&mut self, slot: u32) -> R<T> {
        let (module, sym) = self.slots.variable_name(slot);
        self.must_remember(module, sym)
    }

    // ---- functions and mixins -------------------------------------------

    /// The id of the function or mixin `sym` of `module`, which has this slot
    /// there. `as *` may supply it. NONE if nothing does.
    #[inline(always)]
    pub fn callable(&mut self, v: &Values, member: Member, module: u32, sym: u32, slot: u32) -> R<u32> {
        let id = self.slots.callable(member, slot);
        if id == NONE && self.modules.any_stars() {
            return self.star_callable(v, member, module, sym, slot);
        }
        Ok(id)
    }

    #[cold]
    fn star_callable(&mut self, v: &Values, member: Member, module: u32, sym: u32, slot: u32) -> R<u32> {
        let found = self.modules.star(&self.slots, v, module, member, sym, slot)?;
        Ok(found.map_or(NONE, |slot| self.slots.callable(member, slot)))
    }

    pub fn define(&mut self, member: Member, slot: u32, id: u32) {
        self.slots.define(member, slot, id);
        if member == Member::Function {
            // Results may have used the old one.
            self.results.forget();
        }
    }

    pub fn in_function(&self) -> bool {
        self.results.in_function()
    }

    /// The functions running now did something that repeating their result
    /// would not repeat.
    pub fn impure(&mut self) {
        self.results.impure();
    }

    /// The result of a call if it is known. Otherwise the call runs until
    /// `leave_function`.
    #[inline]
    pub fn enter_function(&mut self, callable: u32, args: &[V]) -> Result<V, Running> {
        self.results.enter(&self.slots, callable, args)
    }

    #[inline]
    pub fn leave_function(&mut self, call: Running, result: V) {
        self.results.leave(&self.slots, call, result);
    }

    // ---- modules --------------------------------------------------------

    /// The module whose top level is running.
    pub fn module(&self) -> u32 {
        self.modules.now()
    }

    /// The module of a path, if it was loaded before. That is an error if
    /// `config` asks for something else.
    pub fn loaded(&self, path: u32, config: &Config) -> R<Option<u32>> {
        self.modules.loaded(&self.slots, path, config)
    }

    /// Runs the next module until `leave_module`.
    pub fn enter_module(&mut self, path: u32, config: Config) {
        self.modules.enter(path, config);
    }

    /// Ends the module. Returns the configuration that nothing used.
    pub fn leave_module(&mut self) -> Config {
        self.modules.leave()
    }

    /// Lets the running module use another one; `ns` is NONE for `as *`.
    pub fn use_module(&mut self, v: &Values, ns: u32, module: u32, at: Span) -> R<()> {
        if ns == NONE {
            self.results.impure();
            self.results.forget();
        }
        self.modules.uses(&self.slots, v, ns, module, at)
    }

    /// Lets the running module use a built-in one. `imported` is whether a
    /// file that it imports does.
    pub fn use_built_in(&mut self, v: &mut Values, ns: u32, name: &'static str, imported: bool) -> R<()> {
        self.modules.use_built_in(&self.slots, v, ns, name, imported)
    }

    /// The module that a namespace stands for in `module`.
    pub fn used_as(&self, v: &Values, module: u32, ns: u32) -> R<Used> {
        self.modules.used_as(v, module, ns)
    }

    /// What `has` finds in the built-in modules that `module` uses with `as *`.
    pub fn star_built_in<T>(&self, module: u32, has: impl Fn(&'static str) -> Option<T>) -> R<Option<T>> {
        self.modules.star_built_in(module, has)
    }

    /// Whether users of `module` see such a variable.
    pub fn has_variable(&self, v: &Values, module: u32, sym: u32) -> bool {
        self.modules.exported(&self.slots, v, module, Member::Var, sym).is_some()
    }

    /// The function or mixin of that name that users of `module` see, or NONE.
    pub fn callable_of(&self, v: &Values, module: u32, member: Member, sym: u32) -> u32 {
        let slot = self.modules.exported(&self.slots, v, module, member, sym);
        slot.map_or(NONE, |slot| self.slots.callable(member, slot))
    }

    /// The slot that `ns.name` stands for.
    pub fn named(&self, v: &Values, r: NsRef, member: Member) -> R<u32> {
        self.modules.named(&self.slots, v, r, member)
    }

    /// The slot that an assignment to `ns.name` sets.
    pub fn named_assigned(&self, v: &Values, r: NsRef) -> R<u32> {
        self.modules.named_assigned(&self.slots, v, r)
    }

    /// The configuration that `with` gives.
    pub fn configure(&mut self, values: Vec<Given>, at: Span) -> Config {
        self.modules.configure(values, at)
    }

    /// Lets `with` set a variable.
    pub fn allow_config(&mut self, module: u32, sym: u32) {
        self.modules.allow_config(module, sym);
    }

    /// The value `with` gives to a variable that is about to get its default,
    /// and its origin.
    #[inline]
    pub fn take_configured(&mut self, slot: u32) -> Option<(V, u32)> {
        self.modules.take_configured(&self.slots, slot)
    }

    /// Whether it would.
    pub fn is_configured(&self, slot: u32) -> bool {
        self.modules.is_configured(&self.slots, slot)
    }

    /// The part of the running configuration that is meant for a module it is
    /// about to forward.
    pub fn pass_config(&self, v: &mut Values, rule: Forward) -> Passed {
        self.modules.pass_config(v, rule)
    }

    /// Whether `@forward` has to give a value to a variable in its `with`.
    pub fn needs_value(&mut self, passed: &mut Passed, sym: u32, default: bool, at: Span) -> bool {
        self.modules.needs_value(passed, sym, default, at)
    }

    /// Makes the running module forward another one.
    pub fn forward(&mut self, v: &mut Values, rule: Forward, module: u32, passed: &Passed, left: Config) -> R<()> {
        self.modules.forward(&mut self.slots, v, rule, module, passed, left)
    }
}

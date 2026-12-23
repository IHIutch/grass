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

use crate::values::sass_modules::{builtin_functions, builtin_mixins, builtin_variables};
use crate::values::*;
use modules::Modules;
pub use modules::{Config, Current, Forward, Given, Importing, Namespaces, NsRef, Passed, Used, VARIABLE};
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
        if self.modules.any_in_blocks() {
            self.results.impure();
        }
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

    /// The name of the variable of a slot.
    pub fn name_of(&self, slot: u32) -> u32 {
        self.slots.variable_name(slot).1
    }

    // ---- functions and mixins -------------------------------------------

    /// The id of the function or mixin `sym`, which has this slot in the
    /// running module. `as *` may supply it. NONE if nothing does.
    #[inline(always)]
    pub fn callable(&mut self, v: &Values, member: Member, sym: u32, slot: u32) -> R<u32> {
        let id = self.slots.callable(member, slot);
        if id == NONE && self.modules.any_stars() {
            return self.star_callable(v, member, sym, slot);
        }
        Ok(id)
    }

    #[cold]
    fn star_callable(&mut self, v: &Values, member: Member, sym: u32, slot: u32) -> R<u32> {
        if self.modules.any_in_blocks() {
            self.results.impure();
        }
        let found = self.modules.star(&self.slots, v, member, sym, slot)?;
        Ok(found.map_or(NONE, |slot| self.slots.callable(member, slot)))
    }

    pub fn define(&mut self, member: Member, slot: u32, id: u32) {
        self.slots.define(member, slot, id);
        self.modules.capture(id);
        if member == Member::Function {
            // Results may have used the old one.
            self.results.forget();
        }
    }

    /// Whether a slot holds a function or mixin.
    pub fn defined(&self, member: Member, slot: u32) -> bool {
        self.slots.defined(member, slot)
    }

    /// Notes a function or mixin that a block defines.
    pub fn capture(&mut self, id: u32) {
        self.modules.capture(id);
    }

    pub fn in_function(&self) -> bool {
        self.results.in_function()
    }

    /// The functions running now did something that repeating their result
    /// would not repeat.
    pub fn impure(&mut self) {
        self.results.impure();
    }

    /// Drops the results of functions, which would not be the same now.
    pub fn forget_results(&mut self) {
        self.results.forget();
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

    pub fn module_of(&self, env: u32) -> u32 {
        self.modules.module_of(env)
    }

    /// The environment of the running code: its namespaces and what else it
    /// sees of other modules.
    pub fn env(&self) -> u32 {
        self.modules.env()
    }

    /// Makes an environment for a file that a module imports.
    pub fn new_env(&mut self, module: u32) -> u32 {
        self.modules.new_env(module)
    }

    /// The namespaces of an environment, with the names of built-in modules.
    pub fn uses_of(&self, env: u32) -> Namespaces {
        self.modules.uses_of(env)
    }

    /// The code that runs next belongs to a callable that was written in this
    /// environment. Returns what to give to `back_to` when it ends.
    #[inline(always)]
    pub fn go_to(&mut self, env: u32, callable: u32) -> R<Current> {
        self.modules.go_to(env, callable)
    }

    #[inline(always)]
    pub fn back_to(&mut self, before: Current) {
        self.modules.back_to(before);
    }

    #[inline(always)]
    pub fn current(&self) -> Current {
        self.modules.current()
    }

    // ---- imports of files that use modules ------------------------------

    /// Starts to run such a file.
    pub fn start_import(&mut self, env: u32, config: Option<Config>) -> Importing {
        self.modules.start_import(env, config)
    }

    /// Ends it, and brings what it forwards in sight of the running code. For
    /// an `@import` in a block that returns their names, and what to give to
    /// `drop_forwards` when the block ends.
    pub fn end_import(&mut self, env: u32, before: Importing, in_block: bool) -> Option<(usize, Vec<(Member, u32)>)> {
        if !self.modules.end_import(env, before) {
            return None;
        }
        self.results.impure();
        self.results.forget();
        if in_block {
            return Some(self.modules.nest_forwards(env));
        }
        self.modules.import_forwards(&mut self.slots, env);
        None
    }

    pub fn drop_forwards(&mut self, before: usize) {
        self.modules.drop_forwards(before);
    }

    /// The slot that an assignment in a block sets if there is no such variable
    /// here, but one that a file in the block forwards.
    pub fn assigned_in_blocks(&self, sym: u32) -> R<Option<u32>> {
        self.modules.in_blocks(Member::Var, sym).map(|slot| self.modules.settable(&self.slots, slot)).transpose()
    }

    /// The configuration for a file with `@forward`: `locals` and all others in
    /// sight. `origin` tells that of a slot.
    pub fn implicit_config(&mut self, v: &Values, locals: Vec<Given>, origin: impl Fn(u32) -> u32) -> R<Config> {
        self.modules.implicit_config(&self.slots, v, locals, origin)
    }

    // ---- loading --------------------------------------------------------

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
    pub fn leave_module(&mut self, v: &mut Values) -> Config {
        self.modules.leave(&self.slots, v)
    }

    /// Lets the running module use another one; `ns` is NONE for `as *`.
    pub fn use_module(&mut self, v: &Values, ns: u32, module: u32, at: Span) -> R<()> {
        if ns == NONE {
            self.results.impure();
            self.results.forget();
        }
        self.modules.uses(&self.slots, v, ns, module, at)
    }

    /// Lets the running code use a built-in one with a namespace.
    pub fn use_built_in(&mut self, ns: u32, name: &'static str) {
        self.modules.use_built_in(ns, name);
    }

    /// Makes the running module the built-in one of this name.
    pub fn fill_built_in(&mut self, v: &mut Values, name: &str) {
        self.modules.is_built_in();
        let module = self.module();
        for &(name, value) in builtin_variables(name) {
            let slot = self.slots.of(module, Member::Var, v.intern_static(name));
            self.slots.set(slot, V::Num(0, value));
        }
        let functions = builtin_functions(name).map(|f| (Member::Function, f));
        for (member, (name, id)) in functions.chain(builtin_mixins(name).map(|m| (Member::Mixin, m))) {
            let slot = self.slots.of(module, member, v.intern_static(name));
            self.slots.define(member, slot, id);
        }
    }

    /// The module that a namespace stands for in an environment.
    pub fn used_as(&self, v: &Values, env: u32, ns: u32) -> R<Used> {
        self.modules.used_as(v, env, ns)
    }

    /// The names of the members that users of a module see, with the value of
    /// each variable and a reference to anything else.
    pub fn members(&mut self, v: &mut Values, module: u32, member: Member) -> Vec<(u32, V)> {
        let all = self.modules.members(&self.slots, v, module, member).into_iter();
        let value = |slot| match member {
            Member::Var => self.slots.value(slot),
            Member::Function => V::Func(self.slots.callable(member, slot)),
            Member::Mixin => V::Mixin(self.slots.callable(member, slot)),
        };
        all.map(|(sym, slot)| (sym, value(slot))).collect()
    }

    /// The path of a module.
    pub fn path_of(&self, module: u32) -> u32 {
        self.modules.path_of(module)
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

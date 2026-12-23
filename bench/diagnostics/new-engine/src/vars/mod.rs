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
pub use modules::{Config, Current, Forward, Given, NsRef, Used, VARIABLE};
use modules::{Env, Merged, Module, Shown, Waiting};
use results::Results;
pub use results::Running;
pub use slots::Member;
use slots::Slots;

#[derive(Default)]
pub struct Vars {
    /// Variables, by module and name, for which the program keeps what Dart
    /// Sass would remember. See `program::REMEMBERED`.
    pub remembered: Vec<(u32, u32)>,
    /// One that turns out to be missing there, so everything has to run again.
    pub forgotten: Option<(u32, u32)>,
    slots: Slots,
    results: Results,
    all: Vec<Module>,
    envs: Vec<Env>,
    /// The environment of the running code.
    pub current: Current,
    /// Lists of what files forward that blocks import, one entry for each
    /// `@forward`, the last being the closest. Dart Sass shares a list among all
    /// environments that were made from one that has it.
    nested: Vec<Vec<Vec<Shown>>>,
    /// Callables that were defined where there was such a list.
    captured: Vec<(u32, u32)>,
    /// Slots of variables that a module has and also forwards from somewhere
    /// else, and the slots there. That is what an assignment reaches, and by
    /// which Dart Sass tells such variables apart.
    hiding: Vec<(u32, u32)>,
    /// The module whose top level is running.
    pub now: u32,
    /// Values waiting for a `!default` in it.
    config: Config,
    configs: u32,
    /// Whether anything but namespaces brings members of others in sight.
    any_stars: bool,
    merged: Merged,
    /// The modules that wait while another one loads.
    waiting: Vec<Waiting>,
}

impl Vars {
    /// The slot of a name at the top level of a module.
    pub fn slot(&mut self, module: u32, member: Member, name: u32) -> u32 {
        self.slots.of(module, member, name)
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
        if value.is_undef() && self.any_stars {
            if let Some(found) = self.star_slot(v, slot)? {
                return Ok(self.read(found));
            }
        }
        Ok(value)
    }

    /// The slot that `variable` reads.
    pub fn holder(&mut self, v: &Values, slot: u32) -> u32 {
        if self.slots.value(slot).is_undef() && self.any_stars {
            return self.star_slot(v, slot).ok().flatten().unwrap_or(slot);
        }
        slot
    }

    #[inline]
    pub fn set(&mut self, slot: u32, value: V) {
        self.results.impure();
        self.slots.set(slot, value);
    }

    /// The slot that an assignment to a variable sets: that of a module used
    /// with `as *` if this module has none.
    #[inline]
    pub fn assigned(&mut self, v: &Values, slot: u32) -> R<u32> {
        if self.any_stars && self.read(slot).is_undef() {
            return self.star_assigned(v, slot);
        }
        Ok(slot)
    }

    /// Stops the compile, which has to start again with `remembered` for this
    /// variable.
    #[cold]
    pub fn must_remember<T>(&mut self, module: u32, sym: u32) -> R<T> {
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
        if id == NONE && self.any_stars {
            let found = self.star(v, member, sym, slot)?;
            return Ok(found.map_or(NONE, |slot| self.slots.callable(member, slot)));
        }
        Ok(id)
    }

    pub fn define(&mut self, member: Member, slot: u32, id: u32) {
        self.slots.define(member, slot, id);
        self.capture(id);
        if member == Member::Function {
            // Results may have used the old one.
            self.results.forget();
        }
    }

    /// Whether a slot holds a function or mixin.
    pub fn defined(&self, member: Member, slot: u32) -> bool {
        self.slots.defined(member, slot)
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

    /// The slot that an assignment in a block sets if there is no such variable
    /// here, but one that a file in the block forwards.
    pub fn assigned_in_blocks(&self, sym: u32) -> R<Option<u32>> {
        self.in_blocks(Member::Var, sym).map(|slot| self.settable(slot)).transpose()
    }

    /// Whether users of `module` see such a variable.
    pub fn has_variable(&self, v: &Values, module: u32, sym: u32) -> bool {
        self.exported(v, module, Member::Var, sym).is_some()
    }

    /// The function or mixin of that name that users of `module` see, or NONE.
    pub fn callable_of(&self, v: &Values, module: u32, member: Member, sym: u32) -> u32 {
        let slot = self.exported(v, module, member, sym);
        slot.map_or(NONE, |slot| self.slots.callable(member, slot))
    }
}

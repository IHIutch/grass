//! What names stand for: variables, functions and mixins at the top level of
//! modules, and the function results that depend on them.
//!
//! These are one layer because a result is only right while the globals it
//! read are unchanged, and because `@use` can make a name mean something else:
//! every read and every write has to pass through here. `slots` finds and
//! holds, `modules` knows who sees what, `results` remembers.

mod links;
mod modules;
mod recorder;
mod results;
mod slots;

use crate::values::*;
pub use links::Keeper;
use links::{Links, is_built_in};
pub use modules::{Config, Current, Forward, Given, Namespaces, NsRef, Used, VARIABLE};
use modules::{Env, Merged, Module, Shown, UNKNOWN, Waiting};
pub use recorder::Record;
use recorder::Recorder;
use results::Results;
pub use results::Running;
pub use slots::Member;
use slots::Slots;

#[derive(Default)]
pub struct Vars {
    slots: Slots,
    /// Slots of variables for which an assignment set that of another module,
    /// and the environment. Dart Sass remembers there from then on that such a
    /// name is global.
    passed_on: Vec<(u32, u32)>,
    /// The module and the name of variables for which it may forget that.
    pub forgets: Vec<(u32, u32)>,
    results: Results,
    pub recorder: Recorder,
    pub links: Links,
    all: Vec<Module>,
    /// The modules by the string id of their path.
    by_path: Table<u32, u32>,
    /// Whether some module has more than one environment.
    imports_with_modules: bool,
    envs: Vec<Env>,
    /// The environment of the running code.
    pub current: Current,
    /// Lists of what files forward that blocks import, one entry for each
    /// `@forward`, the last being the closest. Dart Sass shares a list among all
    /// environments that were made from one that has it.
    nested: Vec<Vec<Vec<Shown>>>,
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
    /// By kind of member and slot of the module that lacks it: the slot that
    /// others supply, NONE or UNKNOWN, and the stamp of the environment for
    /// which that is right.
    found: [Vec<(u32, u32)>; 3],
    stamps: u32,
    /// By slot of a function or mixin whether something else was used because
    /// it holds nothing.
    asked: [Vec<bool>; 2],
    /// The modules that wait while another one loads.
    waiting: Vec<Waiting>,
}

impl Vars {
    pub fn new() -> Self {
        Vars { slots: Slots::new(), results: Results::new(), ..Vars::default() }
    }

    /// The slot of a name at the top level of a module.
    pub fn slot(&mut self, module: u32, member: Member, name: u32) -> u32 {
        self.slots.of(module, member, name)
    }

    // ---- variables ------------------------------------------------------

    /// The value of a slot. The functions running now depend on it.
    pub fn read(&mut self, slot: u32) -> V {
        self.results.note_read(slot);
        self.recorder.note(&self.slots, slot);
        self.slots.value(slot)
    }

    /// The value of a variable, which `as *` may supply. Undef if none does.
    #[inline(always)]
    pub fn variable(&mut self, v: &Values, slot: u32) -> R<V> {
        let value = self.read(slot);
        if value.is_undef() && self.any_stars {
            let known = self.quick_star(Member::Var, slot);
            if known < UNKNOWN {
                return Ok(self.read(known));
            }
            if let Some(found) = self.star_slot(v, slot)? {
                return Ok(self.read(found));
            }
        }
        Ok(value)
    }

    /// The slot that `variable` reads.
    pub fn holder(&mut self, v: &Values, slot: u32) -> u32 {
        if self.slots.value(slot).is_undef() && self.any_stars {
            self.recorder.note(&self.slots, slot);
            return self.star_slot(v, slot).ok().flatten().unwrap_or(slot);
        }
        slot
    }

    pub fn set(&mut self, slot: u32, value: V) {
        self.results.impure();
        if self.recorder.on {
            self.note_write(slot);
        }
        self.slots.set(slot, value);
    }

    /// A variable is about to get a value while someone records.
    fn note_write(&mut self, slot: u32) {
        self.recorder.write(slot);
        if self.slots.value(slot).is_undef() && self.is_done(slot) {
            // From now on the name may mean something else to others.
            self.recorder.lost = Some("a variable that a module gets after it ran");
        }
    }

    // ---- compiles after an edit -----------------------------------------

    /// Before the program runs again.
    pub fn start_over(&mut self) {
        self.slots.start_over();
        self.results.start_over();
        self.links.start_over();
        self.unload();
    }

    /// Starts to record a statement.
    pub fn start_record(&mut self) {
        self.recorder.start(self.links.hides, self.links.pass);
    }

    pub fn end_record(&mut self) -> Record {
        let mut record = std::mem::take(&mut self.recorder.record);
        for (slot, value, origin) in &mut record.writes {
            (*value, *origin) = (self.slots.value(*slot), self.slots.origin(*slot));
        }
        record
    }

    /// Whether a statement with this record would do the same now.
    pub fn holds(&self, v: &Values, record: &Record) -> bool {
        let moved = |what: u32| self.links.moved.get(&what).is_some_and(|&pass| pass > record.pass);
        let config = self.has_config() || !record.taken.is_empty();
        !record.vague
            && record.hides == self.links.hides
            && (self.links.settled || record.notes.is_empty())
            && record.notes.iter().all(|n| self.recorder.holds(&self.slots, n))
            && (!config || self.gives_same(v, record))
            && (self.links.moved.is_empty()
                || !record.notes.iter().any(|n| moved(n.what)) && !record.writes.iter().any(|w| moved(w.0)))
    }

    /// Does what that statement did.
    pub fn repeat(&mut self, record: &mut Record) {
        record.pass = self.links.pass;
        if !record.taken.is_empty() {
            self.take_again(&record.taken);
        }
        for &(slot, value, origin) in &record.writes {
            self.restore(slot, value, origin);
        }
        for &(member, slot, id) in &record.defines {
            self.slots.define(member, slot, id);
            self.forget_results_with(member);
            if self.links.is_hiding(member, slot) {
                self.links.hide(slot, id);
            }
        }
    }

    /// Gives a variable the value that a statement gave it before.
    pub fn restore(&mut self, slot: u32, value: V, origin: u32) {
        self.slots.set(slot, value);
        self.slots.set_origin(slot, origin);
    }

    fn forget_results_with(&mut self, member: Member) {
        match member {
            Member::Function => self.results.forget(),
            _ => self.results.forget_mixins(),
        }
    }

    /// Where the value of a variable was written, if that is tracked.
    pub fn origin(&self, slot: u32) -> u32 {
        self.slots.origin(slot)
    }

    /// Says it for the value that it is about to get.
    pub fn set_origin(&mut self, slot: u32, origin: u32) {
        // A function that repeats its result would not do this again.
        self.results.impure();
        self.slots.set_origin(slot, origin);
    }

    /// The slot that an assignment to a variable sets: that of a module used
    /// with `as *` if this module has none.
    pub fn assigned(&mut self, v: &Values, slot: u32) -> R<u32> {
        if self.any_stars && self.read(slot).is_undef() {
            return self.star_assigned(v, slot);
        }
        Ok(slot)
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
        if self.recorder.on {
            self.note_callable(member, sym, slot);
        }
        if id == NONE && self.any_stars {
            let found = match self.quick_star(member, slot) {
                UNKNOWN => self.star(v, member, sym, slot)?,
                found => Some(found).filter(|&s| s != NONE),
            };
            if let Some(slot) = found.filter(|_| self.recorder.on) {
                self.note_callable(member, sym, slot);
            }
            let Some(other) = found else { return Ok(NONE) };
            self.asked_in_vain(member, slot);
            return Ok(self.slots.callable(member, other));
        }
        Ok(id)
    }

    /// Something else was used because this slot holds nothing. For a function
    /// with the name of a built-in one that is always taken to be so.
    pub fn asked_in_vain(&mut self, member: Member, slot: u32) {
        let asked = &mut self.asked[usize::from(member == Member::Mixin)];
        if asked.len() <= slot as usize {
            asked.resize(slot as usize * 2 + 64, false);
        }
        asked[slot as usize] = true;
    }

    #[inline(never)]
    fn note_callable(&mut self, member: Member, sym: u32, slot: u32) {
        if member == Member::Function && is_built_in(sym) {
            // See `Links::hides`.
            return;
        }
        let what = slot | if member == Member::Function { recorder::FUNCTION } else { recorder::MIXIN };
        self.results.note_read(what);
        self.recorder.note(&self.slots, what);
    }

    /// Something was said that repeating the result of the functions running now
    /// has to say too.
    pub fn note_said(&mut self, said: u32) {
        self.results.note_read(said | recorder::SAID);
    }

    /// `built_in` says whether a built-in function has that name.
    pub fn define(&mut self, member: Member, slot: u32, id: u32, built_in: bool) -> R<()> {
        self.capture()?;
        self.results.impure();
        if self.recorder.on {
            self.recorder.record.defines.push((member, slot, id));
            if built_in {
                self.links.hide(slot, id);
            }
        }
        let asked = self.asked[usize::from(member == Member::Mixin)].get(slot as usize).is_some_and(|&asked| asked);
        if built_in || asked || self.slots.callable(member, slot) != NONE {
            // Results may have used what it replaces.
            self.forget_results_with(member);
        }
        self.slots.define(member, slot, id);
        Ok(())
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

    /// What runs now may do something else each time.
    pub fn varies(&mut self) {
        self.results.impure();
        self.recorder.record.vague = true;
    }

    /// Drops the results of functions, which would not be the same now.
    pub fn forget_results(&mut self) {
        self.results.forget();
    }

    /// The result of a call if it is known. Otherwise the call runs until
    /// `leave_function`.
    pub fn enter_function(&mut self, callable: u32, args: &[V]) -> Result<V, Running> {
        self.results.enter(&self.slots, &mut self.recorder, callable, args)
    }

    pub fn leave_function(&mut self, call: Running, result: V) {
        self.results.leave(&self.slots, &self.recorder, call, result);
    }

    /// The same for a mixin without parameters: what it prints.
    pub fn enter_mixin(&mut self, mixin: u32) -> Result<Lines, Option<Running>> {
        self.results.enter_mixin(&self.slots, &mut self.recorder, mixin)
    }

    pub fn leave_mixin(&mut self, call: Running, printed: Option<Lines>) {
        self.results.leave_mixin(&self.slots, &self.recorder, call, printed);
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

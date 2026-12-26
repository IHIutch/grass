//! What the names of other modules stood for when the code found them. A
//! compile after an edit loads every module again. Where such a name stands for
//! something else then, whatever looked at it has to run again.

use super::modules::{Shown, UNKNOWN, Used};
use super::recorder::{FUNCTION, MIXIN};
use super::{Member, NsRef, Vars};
use crate::values::builtins::BUILTINS;
use crate::values::*;

/// The part of the program that keeps the slot that a reference found.
#[derive(Clone, Copy)]
pub enum Keeper {
    Expr(u32),
    Call(u32),
}

/// A reference `ns.name` that was found once and for all.
struct Named {
    by: Keeper,
    /// Its number in `Ast::ns_refs`.
    number: u32,
    name: NsRef,
    member: Member,
    slot: u32,
}

#[derive(Default)]
pub struct Links {
    /// Whether what the running code finds is final: no `@use` follows.
    pub settled: bool,
    /// By environment what it saw of other modules, as a hash.
    seen: Table<u32, u64>,
    named: Table<u32, Vec<Named>>,
    /// The slots that `as *` supplied, by environment, kind and own slot. The
    /// second one is what an assignment sets.
    starred: Table<(u32, Member, u32), [u32; 2]>,
    /// The number of this compile, and that of the last one in which a slot,
    /// as in `Note::what`, was found under another name or no more.
    pub pass: u32,
    pub moved: Table<u32, u32>,
    /// The functions that are named like a built-in one, by slot, and a hash of
    /// all that defined one or brought one in sight so far, and of all that
    /// `@import`s brought in sight. Nobody notes the look at such a name.
    hiding: Vec<u32>,
    pub hides: u64,
}

fn kind(member: Member) -> u32 {
    [0, FUNCTION, MIXIN][member as usize]
}

/// Whether a function hides a built-in one.
pub fn is_built_in(sym: u32) -> bool {
    sym < BUILTINS.len() as u32 + FIRST_NAME
}

impl Links {
    pub fn start_over(&mut self) {
        self.pass += 1;
        (self.hides, self.settled) = (0, false);
    }

    /// Notes what `as *` or an `@import` supplied.
    pub fn star(&mut self, env: u32, member: Member, own: u32, found: [u32; 2]) {
        let known = self.starred.entry((env, member, own)).or_insert(found);
        if *known != found {
            // It depends on the statement, so this is never what it is at the end.
            *known = [UNKNOWN, NONE];
        }
    }

    /// An `@import` brings these names in sight of the statements after it.
    pub(super) fn imports(&mut self, forwarded: &[Shown]) {
        let of = |shown: &Shown| u64::from(shown.sym) << 32 | u64::from(shown.slot | kind(shown.member));
        self.hides = forwarded.iter().fold(mix(self.hides, 1), |hash, shown| mix(hash, of(shown)));
    }

    /// A function with the name of a built-in one is defined.
    pub fn hide(&mut self, slot: u32, id: u32) {
        if !self.hiding.contains(&slot) {
            self.hiding.push(slot);
        }
        self.hides = mix(self.hides, u64::from(slot) << 32 | u64::from(id));
    }

    pub fn is_hiding(&self, member: Member, slot: u32) -> bool {
        member == Member::Function && self.hiding.contains(&slot)
    }

    fn moves(&mut self, member: Member, slot: u32) {
        if slot < UNKNOWN {
            self.moved.insert(slot | kind(member), self.pass);
        }
    }
}

impl Vars {
    /// Whether a reference may keep the slot that it found.
    pub fn keeps(&mut self, by: Keeper, number: u32, name: NsRef, member: Member, slot: u32) -> bool {
        if !self.recorder.on {
            return true;
        }
        if self.links.settled {
            self.links.named.entry(name.env).or_default().push(Named { by, number, name, member, slot });
        }
        self.links.settled
    }

    /// The running code has all of its `@use`s and `@forward`s. Returns the
    /// references that have to find their slots again, with their numbers.
    pub fn settle_links(&mut self, v: &Values) -> Vec<(Keeper, u32)> {
        self.links.settled = true;
        let env = self.current.env;
        let mut seen = 0;
        for &(ns, used) in &self.envs[env as usize].uses {
            let what = match used {
                Used::Module(module) => mix(u64::from(module), self.all[module as usize].shows),
                Used::BuiltIn(name) => hash_bytes(name.as_bytes()),
            };
            seen = mix(mix(seen, ns.into()), what);
        }
        for &(module, _) in &self.envs[env as usize].stars {
            seen = mix(mix(seen, module.into()), self.all[module as usize].shows);
        }
        if self.links.seen.insert(env, seen).is_none_or(|before| before == seen) {
            return Vec::new();
        }
        let mut again = Vec::new();
        let mut named = self.links.named.remove(&env).unwrap_or_default();
        named.retain(|n| {
            let same = matches!(self.named(v, n.name, n.member), Ok(slot) if slot == n.slot);
            if !same {
                self.links.moves(n.member, n.slot);
                if n.member == Member::Function && is_built_in(n.name.sym) {
                    self.recorder.lost = Some("another function with the name of a built-in one");
                }
                again.push((n.by, n.number));
            }
            same
        });
        self.links.named.insert(env, named);
        for (member, sym, own) in self.slots.members_of(self.module_of(env)).to_vec() {
            let found = self.look(v, env, member, sym).map_or([UNKNOWN; 2], |found| self.star_and_set(member, found));
            let known = self.links.starred.get(&(env, member, own)).copied().unwrap_or([NONE; 2]);
            if known != found {
                self.links.moves(member, own);
                self.links.moves(member, known[0]);
                self.links.starred.remove(&(env, member, own));
            }
        }
        again
    }

    /// A slot that `as *` supplies with the one that an assignment sets.
    pub(super) fn star_and_set(&self, member: Member, found: u32) -> [u32; 2] {
        [found, if member == Member::Var && found != NONE { self.hidden(found) } else { found }]
    }

    /// What users of the module that ends see of it, as a hash, and the same for
    /// functions that are named like a built-in one.
    pub(super) fn note_shown(&mut self) {
        let (mut shows, mut hides) = (0u64, 0u64);
        for &(member, sym, slot) in self.slots.members_of(self.now).iter().filter(|m| self.slots.defined(m.0, m.2)) {
            let one = mix(u64::from(slot), kind(member).into());
            // The order is that of the first compile that knew the name.
            shows = shows.wrapping_add(one);
            if member == Member::Function && is_built_in(sym) {
                hides = hides.wrapping_add(one);
            }
        }
        for source in &self.envs[self.current.env as usize].sources {
            let module = &self.all[source.module as usize];
            shows = source.names.iter().fold(mix(shows, module.shows), |hash, &name| mix(hash, name.into()));
            shows = mix(shows, u64::from(source.prefix) << 2 | u64::from(source.show) << 1 | u64::from(source.hide));
            hides = hides.wrapping_add(module.hides);
        }
        shows = self.hiding.iter().fold(shows, |hash, &(own, other)| mix(mix(hash, own.into()), other.into()));
        let module = &mut self.all[self.now as usize];
        (module.shows, module.hides) = (shows, hides);
    }
}

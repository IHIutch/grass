//! Global variables and the function results that depend on them. The two are
//! one layer because a result is only right while the globals it read are
//! unchanged: every read and every write has to pass through here.

mod slots;

use crate::values::*;
pub use slots::{Member, Slots};

/// The build without this rule runs every call.
const ON: bool = cfg!(not(feature = "no-memo"));

struct Entry {
    hash: u64,
    callable: u32,
    args: u32,
    args_len: u32,
    deps: u32,
    deps_len: u32,
    /// The last moment every dependency was known to be unchanged.
    epoch: u32,
    result: V,
}

/// A function call that is running.
pub struct Running {
    hash: u64,
    callable: u32,
    /// Where its arguments are in `Vars::args`.
    args: u32,
    args_len: u32,
    /// What to go back to.
    stamp: u32,
    reads: usize,
    impure: u32,
}

pub struct Vars {
    pub slots: Slots,
    table: Vec<u32>,
    entries: Vec<Entry>,
    args: Vec<V>,
    /// (global slot, version)
    deps: Vec<(u32, u32)>,
    /// Globals read by the functions running now.
    reads: Vec<u32>,
    /// Per global: the run that last recorded a read of it.
    seen: Col<u32>,
    stamp: u32,
    stamps: u32,
    /// Functions running now.
    running: u32,
    /// Counts events that make a result unsafe to remember.
    impure: u32,
    /// Moves when any global changes.
    epoch: u32,
}

impl Vars {
    pub fn new() -> Self {
        Vars {
            slots: Slots::new(),
            table: vec![NONE; 1 << 12],
            entries: Vec::with_capacity(1024),
            args: Vec::with_capacity(2048),
            deps: Vec::with_capacity(1024),
            reads: Vec::with_capacity(256),
            seen: Col::new(NONE),
            stamp: 0,
            stamps: 0,
            running: 0,
            impure: 0,
            epoch: 0,
        }
    }

    // ---- variables ------------------------------------------------------

    /// The value of a global. The functions running now depend on it.
    #[inline]
    pub fn read_global(&mut self, slot: u32) -> V {
        self.note_read(slot);
        self.slots.value(slot)
    }

    #[inline(never)]
    fn note_read(&mut self, slot: u32) {
        if ON && self.running > 0 && self.seen.get(slot) != self.stamp {
            self.seen.set(slot, self.stamp);
            self.reads.push(slot);
        }
    }

    #[inline]
    pub fn set_global(&mut self, slot: u32, v: V) {
        self.epoch += u32::from(self.slots.set(slot, v));
        if self.running > 0 {
            self.impure += 1;
        }
    }

    // ---- function results -----------------------------------------------

    pub fn in_function(&self) -> bool {
        self.running > 0
    }

    /// The functions running now did something that repeating their result
    /// would not repeat.
    pub fn impure(&mut self) {
        self.impure += 1;
    }

    /// Drops every result, as when a function gets another definition.
    pub fn forget(&mut self) {
        if !self.entries.is_empty() {
            self.table.fill(NONE);
            self.entries.clear();
            self.args.clear();
            self.deps.clear();
        }
    }

    /// The result of a call if it is known. Otherwise the call runs until
    /// `leave_function`.
    #[inline]
    pub fn enter_function(&mut self, callable: u32, args: &[V]) -> Result<V, Running> {
        let mut hash = u64::from(callable);
        if ON {
            for v in args {
                let (a, b) = v.words();
                hash = mix(hash ^ a, b);
            }
            if let Some(v) = self.find(hash, callable, args) {
                return Ok(v);
            }
        }
        self.stamps += 1;
        let call = Running {
            hash,
            callable,
            args: self.args.len() as u32,
            args_len: args.len() as u32,
            stamp: std::mem::replace(&mut self.stamp, self.stamps),
            reads: self.reads.len(),
            impure: self.impure,
        };
        if ON {
            self.args.extend_from_slice(args);
        }
        self.running += 1;
        Err(call)
    }

    /// Ends a call and remembers its result, if that is safe.
    #[inline]
    pub fn leave_function(&mut self, call: Running, result: V) {
        self.running -= 1;
        self.stamp = call.stamp;
        if ON && self.impure == call.impure {
            self.remember(call, result);
        }
        if self.running == 0 {
            self.reads.clear();
        }
    }

    fn find(&mut self, hash: u64, callable: u32, args: &[V]) -> Option<V> {
        let mask = self.table.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let e = self.table[at];
            if e == NONE {
                return None;
            }
            let entry = &self.entries[e as usize];
            if entry.hash == hash && entry.callable == callable && entry.args_len as usize == args.len() {
                let key = &self.args[entry.args as usize..entry.args as usize + args.len()];
                if key == args {
                    let (deps, len) = (entry.deps as usize, entry.deps_len as usize);
                    if entry.epoch != self.epoch {
                        let fresh = self.deps[deps..deps + len]
                            .iter()
                            .all(|&(slot, version)| self.slots.version(slot) == version);
                        if !fresh {
                            return None;
                        }
                        self.entries[e as usize].epoch = self.epoch;
                    }
                    if self.running > 0 {
                        for i in deps..deps + len {
                            let slot = self.deps[i].0;
                            self.read_global(slot);
                        }
                    }
                    return Some(self.entries[e as usize].result);
                }
            }
            at = (at + 1) & mask;
        }
    }

    fn remember(&mut self, call: Running, result: V) {
        let deps = self.deps.len();
        for i in call.reads..self.reads.len() {
            let slot = self.reads[i];
            let dep = (slot, self.slots.version(slot));
            if !self.deps[deps..].contains(&dep) {
                self.deps.push(dep);
            }
        }
        let entry = Entry {
            hash: call.hash,
            callable: call.callable,
            args: call.args,
            args_len: call.args_len,
            deps: deps as u32,
            deps_len: (self.deps.len() - deps) as u32,
            epoch: self.epoch,
            result,
        };
        let mask = self.table.len() - 1;
        let mut at = call.hash as usize & mask;
        loop {
            let e = self.table[at];
            if e == NONE {
                break;
            }
            // A stale entry for the same call makes way.
            let old = &self.entries[e as usize];
            if old.hash == call.hash && old.callable == call.callable {
                self.entries[e as usize] = entry;
                return;
            }
            at = (at + 1) & mask;
        }
        self.table[at] = self.entries.len() as u32;
        self.entries.push(entry);
        if self.entries.len() * 2 > self.table.len() {
            let size = self.table.len() * 4;
            self.table = vec![NONE; size];
            for (i, e) in self.entries.iter().enumerate() {
                let mut at = e.hash as usize & (size - 1);
                while self.table[at] != NONE {
                    at = (at + 1) & (size - 1);
                }
                self.table[at] = i as u32;
            }
        }
    }
}

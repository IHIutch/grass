//! The results of function calls, by function and arguments. One is right as
//! long as the globals that its run read are unchanged.

use super::recorder::Recorder;
use super::slots::Slots;
use crate::values::*;
use std::ops::Range;

struct Entry {
    callable: u32,
    args: Range<usize>,
    /// The globals it read.
    deps: Range<usize>,
    result: V,
}

/// A function call that is running.
pub struct Running {
    hash: u64,
    callable: u32,
    /// Where its arguments are in `Results::args`.
    args: Range<usize>,
    /// What to go back to.
    start: usize,
    impure: u32,
}

#[derive(Default)]
pub struct Results {
    /// By the hash of function and arguments.
    entries: Table<u64, Entry>,
    args: Vec<V>,
    /// Globals and their values. See `Recorder::value`.
    deps: Vec<(u32, V)>,
    /// Those read by the functions running now, and where those of the
    /// innermost one start.
    reads: Vec<u32>,
    start: usize,
    /// Functions running now.
    running: u32,
    /// Counts events that make a result unsafe to remember.
    impure: u32,
}

impl Results {
    pub fn new() -> Self {
        let entries = Table::with_capacity_and_hasher(1 << 11, Default::default());
        Results { entries, args: room(), deps: room(), ..Results::default() }
    }

    pub fn in_function(&self) -> bool {
        self.running > 0
    }

    /// The functions running now depend on this global.
    pub fn note_read(&mut self, what: u32) {
        if self.running > 0 && !self.reads[self.start..].contains(&what) {
            self.reads.push(what);
        }
    }

    /// The functions running now did something that repeating their result
    /// would not repeat.
    pub fn impure(&mut self) {
        self.impure += 1;
    }

    /// Drops every result, as when a function gets another definition.
    pub fn forget(&mut self) {
        self.entries.clear();
    }

    /// The result of a call if it is known. Otherwise the call runs until
    /// `leave`.
    pub fn enter(&mut self, slots: &Slots, seen: &mut Recorder, callable: u32, args: &[V]) -> Result<V, Running> {
        let hash = args.iter().fold(u64::from(callable), |hash, v| mix(hash ^ v.words().0, v.words().1));
        if let Some(entry) = self.entries.get(&hash) {
            let deps = entry.deps.clone();
            let fresh = |&(what, value): &(u32, V)| seen.value(slots, what) == value;
            if entry.callable == callable
                && self.args[entry.args.clone()] == *args
                && self.deps[deps.clone()].iter().all(fresh)
            {
                let result = entry.result;
                for i in deps {
                    self.note_read(self.deps[i].0);
                    seen.note(slots, self.deps[i].0);
                }
                return Ok(result);
            }
        }
        let from = self.args.len();
        self.args.extend_from_slice(args);
        self.running += 1;
        let start = std::mem::replace(&mut self.start, self.reads.len());
        Err(Running { hash, callable, args: from..self.args.len(), start, impure: self.impure })
    }

    /// Ends a call and remembers its result, if that is safe.
    pub fn leave(&mut self, slots: &Slots, seen: &Recorder, call: Running, result: V) {
        self.running -= 1;
        let reads = std::mem::replace(&mut self.start, call.start);
        if self.impure == call.impure {
            let from = self.deps.len();
            self.deps.extend(self.reads[reads..].iter().map(|&what| (what, seen.value(slots, what))));
            let entry = Entry { callable: call.callable, args: call.args, deps: from..self.deps.len(), result };
            self.entries.insert(call.hash, entry);
        }
        if self.running == 0 {
            self.reads.clear();
        }
    }
}

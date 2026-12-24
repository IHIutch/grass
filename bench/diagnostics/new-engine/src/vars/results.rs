//! The results of function calls, by function and arguments, and what mixins
//! printed. One is right as long as the globals that its run read are unchanged.

use super::recorder::{Recorder, origin};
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

/// What a mixin without parameters did, if that was only to print
/// declarations.
struct Included {
    deps: Range<usize>,
    /// Where the values of these were written, which a source map says.
    origins: Vec<u32>,
    printed: Lines,
}

/// A call that is running.
pub struct Running {
    hash: u64,
    callable: u32,
    /// Where its arguments are in `Results::args`.
    args: Range<usize>,
    /// What to go back to.
    start: usize,
    since: u32,
    impure: u32,
}

#[derive(Default)]
pub struct Results {
    /// By the hash of function and arguments.
    entries: Table<u64, Entry>,
    /// None for a mixin that did anything else.
    included: Table<u32, Option<Included>>,
    args: Vec<V>,
    /// Globals and their values. See `Recorder::value`.
    deps: Vec<(u32, V)>,
    /// Those read by the calls running now, and where those of the
    /// innermost one start.
    reads: Vec<u32>,
    start: usize,
    /// Calls running now, and how many of them are of mixins.
    running: u32,
    mixins: u32,
    /// Counts events that make a result unsafe to remember.
    impure: u32,
    /// How many there were when the innermost call began.
    since: u32,
}

impl Results {
    pub fn new() -> Self {
        let entries = Table::with_capacity_and_hasher(1 << 11, Default::default());
        Results { entries, args: room(), deps: room(), ..Results::default() }
    }

    /// No call is running, even if an error ended the last one.
    pub fn start_over(&mut self) {
        self.forget();
        self.args.clear();
        self.deps.clear();
        self.reads.clear();
        (self.start, self.running, self.mixins, self.since) = (0, 0, 0, self.impure);
    }

    pub fn in_function(&self) -> bool {
        self.running > self.mixins
    }

    /// The calls running now depend on this global.
    pub fn note_read(&mut self, what: u32) {
        if self.running > 0 && self.impure == self.since && !self.reads[self.start..].contains(&what) {
            self.reads.push(what);
        }
    }

    /// The calls running now did something that repeating their result
    /// would not repeat.
    pub fn impure(&mut self) {
        self.impure += 1;
    }

    /// Drops every result, as when a function gets another definition.
    pub fn forget(&mut self) {
        self.entries.clear();
        self.included.clear();
    }

    /// Drops what mixins printed, as when one gets another definition.
    pub fn forget_mixins(&mut self) {
        self.included.clear();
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
        Err(Running {
            hash,
            callable,
            args: from..self.args.len(),
            start,
            since: std::mem::replace(&mut self.since, self.impure),
            impure: self.impure,
        })
    }

    /// Ends a call and remembers its result, if that is safe.
    pub fn leave(&mut self, slots: &Slots, seen: &Recorder, call: Running, result: V) {
        self.running -= 1;
        self.since = call.since;
        let reads = std::mem::replace(&mut self.start, call.start);
        if self.impure == call.impure {
            let from = self.deps.len();
            self.deps.extend(self.reads[reads..].iter().map(|&what| (what, seen.value(slots, what))));
            let entry = Entry { callable: call.callable, args: call.args, deps: from..self.deps.len(), result };
            self.entries.insert(call.hash, entry);
        }
        if self.running == 0 {
            self.reads.clear();
        } else if self.mixins > 0 {
            self.merge_reads(reads);
        }
    }

    /// Leaves out what the call around the one that ended had read before. A
    /// mixin may call many functions that read the same.
    #[inline(never)]
    fn merge_reads(&mut self, from: usize) {
        let mut end = from;
        // Nobody will ask if that did more than read.
        let known = if self.impure == self.since { self.reads.len() } else { from };
        for i in from..known {
            let what = self.reads[i];
            if !self.reads[self.start..end].contains(&what) {
                self.reads[end] = what;
                end += 1;
            }
        }
        self.reads.truncate(end);
    }

    /// What `mixin` prints if that is known. Otherwise it runs, until
    /// `leave_mixin` if there is a call.
    pub fn enter_mixin(&mut self, slots: &Slots, seen: &mut Recorder, mixin: u32) -> Result<Lines, Option<Running>> {
        match self.included.get(&mixin) {
            Some(None) => return Err(None),
            Some(Some(Included { deps, origins, printed })) => {
                let (deps, printed) = (deps.clone(), *printed);
                let fresh = |(&(what, value), &from): (&(u32, V), &u32)| {
                    seen.value(slots, what) == value && origin(slots, what) == from
                };
                if self.deps[deps.clone()].iter().zip(origins).all(fresh) {
                    for i in deps {
                        self.note_read(self.deps[i].0);
                        seen.note(slots, self.deps[i].0);
                    }
                    return Ok(printed);
                }
            }
            None => {}
        }
        self.running += 1;
        self.mixins += 1;
        let start = std::mem::replace(&mut self.start, self.reads.len());
        Err(Some(Running {
            hash: 0,
            callable: mixin,
            args: 0..0,
            start,
            since: std::mem::replace(&mut self.since, self.impure),
            impure: self.impure,
        }))
    }

    /// Ends it. `printed` is None if it printed anything but declarations.
    pub fn leave_mixin(&mut self, slots: &Slots, seen: &Recorder, call: Running, printed: Option<Lines>) {
        self.running -= 1;
        self.mixins -= 1;
        self.since = call.since;
        let reads = std::mem::replace(&mut self.start, call.start);
        let included = printed.filter(|_| self.impure == call.impure).map(|printed| {
            let from = self.deps.len();
            self.deps.extend(self.reads[reads..].iter().map(|&what| (what, seen.value(slots, what))));
            let origins = self.reads[reads..].iter().map(|&what| origin(slots, what)).collect();
            Included { deps: from..self.deps.len(), origins, printed }
        });
        self.included.insert(call.callable, included);
        if self.running == 0 {
            self.reads.clear();
        } else {
            self.merge_reads(reads);
        }
    }
}

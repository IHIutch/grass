//! What a statement at the top level of a file reads and writes, so that the
//! next compile knows whether it would do the same again. Only a compile that
//! others may follow looks at this.

use super::modules::Given;
use super::slots::{Member, Slots};
use crate::values::*;

/// What a note is about: a slot of one kind, or something that was said.
pub const FUNCTION: u32 = 1 << 30;
pub const MIXIN: u32 = 2 << 30;
pub const SAID: u32 = 3 << 30;
const KIND: u32 = 3 << 30;

/// Something that was looked at, with what it was.
#[derive(Clone, Copy)]
pub struct Note {
    pub what: u32,
    pub value: V,
    /// Where the value of a variable was written, if that is tracked.
    pub origin: u32,
}

#[derive(Default)]
pub struct Recorder {
    pub on: bool,
    /// The number of the statement, and that of the last one that has a note
    /// for something or wrote it.
    now: u32,
    noted: [Vec<u32>; 3],
    written: Vec<u32>,
    pub notes: Vec<Note>,
    pub writes: Vec<u32>,
    /// The functions and mixins that it defined.
    pub defines: Vec<(Member, u32, u32)>,
    /// What was repeated together with the result of a function.
    pub said: Vec<u32>,
    /// What came from a `with`.
    pub taken: Vec<Given>,
    /// What was said in this compile, by number.
    pub heard: Vec<bool>,
    /// Why the next compile has to start from nothing.
    pub lost: Option<&'static str>,
    /// Whether the statement has to run again in any case.
    pub vague: bool,
    /// Whether it cannot run again by itself, because it loaded a module.
    pub solid: bool,
    /// Whether this is not the first compile.
    pub again: bool,
}

/// What a statement leaves in a `Recorder`.
pub struct Record {
    pub notes: Vec<Note>,
    pub writes: Vec<u32>,
    pub defines: Vec<(Member, u32, u32)>,
    pub said: Vec<u32>,
    pub taken: Vec<Given>,
    pub vague: bool,
    pub solid: bool,
}

fn first_time(list: &mut Vec<u32>, slot: u32, now: u32) -> bool {
    if list.len() <= slot as usize {
        list.resize(slot as usize * 2 + 64, 0);
    }
    std::mem::replace(&mut list[slot as usize], now) != now
}

/// Where the value of a variable was written, if that is tracked.
pub fn origin(slots: &Slots, what: u32) -> u32 {
    if what & KIND == 0 { slots.origin(what) } else { NONE }
}

impl Recorder {
    /// Starts to record another statement. What was recorded so far goes to
    /// the caller, who may give it back.
    pub fn start(&mut self) -> Record {
        self.now += 1;
        self.take()
    }

    pub fn take(&mut self) -> Record {
        Record {
            notes: std::mem::take(&mut self.notes),
            writes: std::mem::take(&mut self.writes),
            defines: std::mem::take(&mut self.defines),
            said: std::mem::take(&mut self.said),
            taken: std::mem::take(&mut self.taken),
            vague: std::mem::take(&mut self.vague),
            solid: std::mem::take(&mut self.solid),
        }
    }

    pub fn give_back(&mut self, record: Record) {
        self.now += 1;
        Record {
            notes: self.notes,
            writes: self.writes,
            defines: self.defines,
            said: self.said,
            taken: self.taken,
            vague: self.vague,
            solid: self.solid,
        } = record;
    }

    #[inline(always)]
    pub fn note(&mut self, slots: &Slots, what: u32) {
        if self.on {
            self.note_now(slots, what);
        }
    }

    #[inline(never)]
    fn note_now(&mut self, slots: &Slots, what: u32) {
        let slot = what & !KIND;
        if what & KIND == SAID {
            self.said.push(slot);
        } else if first_time(&mut self.noted[(what >> 30) as usize], slot, self.now) {
            self.notes.push(Note { what, value: self.value(slots, what), origin: origin(slots, what) });
        }
    }

    #[inline(always)]
    pub fn write(&mut self, slot: u32) {
        if self.on {
            self.write_now(slot);
        }
    }

    #[inline(never)]
    fn write_now(&mut self, slot: u32) {
        if first_time(&mut self.written, slot, self.now) {
            self.writes.push(slot);
            // What it reads from now on is its own.
            first_time(&mut self.noted[0], slot, self.now);
        }
    }

    /// What there is now. It is the same value again if it was so before.
    pub fn value(&self, slots: &Slots, what: u32) -> V {
        let slot = what & !KIND;
        match what & KIND {
            0 => slots.value(slot),
            FUNCTION => V::Func(slots.callable(Member::Function, slot)),
            MIXIN => V::Mixin(slots.callable(Member::Mixin, slot)),
            _ => V::Bool(self.heard[slot as usize]),
        }
    }

    /// Whether a note is still right.
    pub fn holds(&self, slots: &Slots, note: &Note) -> bool {
        self.value(slots, note.what) == note.value && origin(slots, note.what) == note.origin
    }
}

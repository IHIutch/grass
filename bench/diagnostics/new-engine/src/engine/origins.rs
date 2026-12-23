//! Where the value of each variable was written. A few messages and all
//! source maps point there instead of at the variable.
//!
//! Tracking is off unless the compile makes a map. If a message needs it, or
//! if a map needs it inside functions too, the compile starts again with all
//! of it on.

use super::eval::*;
use crate::SourceMap;
use crate::program::*;
use crate::sheet::Map;
use crate::values::*;

/// Marks an origin that is a place in `Origins::places`. Others are
/// expressions.
const PLACE: u32 = 1 << 31;

/// Which assignments to track.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Track {
    None,
    /// All but those in functions.
    Rules,
    All,
}

pub(super) struct Origins {
    /// Whether local variables count now.
    pub on: bool,
    pub track: Track,
    /// A message or a map needed one that was not tracked.
    pub missed: bool,
    /// By place in the stack.
    local: Vec<u32>,
    /// By slot.
    global: Vec<u32>,
    places: Vec<Span>,
}

impl Origins {
    pub fn new(track: Track) -> Self {
        let (local, global, places) = Default::default();
        Origins { on: track != Track::None, track, missed: false, local, global, places }
    }

    /// Leaves the rules for a function. Returns what `on` was.
    #[inline(always)]
    pub fn enter_function(&mut self) -> bool {
        std::mem::replace(&mut self.on, self.track == Track::All)
    }

    /// The origin of what the call at `place` collects.
    /// The origin of what a place on the stack holds, or of a global variable.
    /// NONE if these are not tracked.
    pub fn of_local(&self, at: usize) -> u32 {
        self.local.get(at).copied().unwrap_or(NONE)
    }
    pub fn of_global(&self, slot: u32) -> u32 {
        self.global.get(slot as usize).copied().unwrap_or(NONE)
    }

    pub fn of_place(&mut self, place: Span) -> u32 {
        self.places.push(place);
        PLACE | (self.places.len() as u32 - 1)
    }

    /// Notes one for a place in the stack.
    pub fn note(&mut self, at: usize, origin: u32) {
        put_at(&mut self.local, at, origin);
    }

    /// Copies those of `count` places in the stack.
    pub fn copy(&mut self, from: usize, to: usize, count: usize) {
        for i in 0..count {
            self.note(to + i, self.local.get(from + i).copied().unwrap_or(NONE));
        }
    }
}

fn put_at(list: &mut Vec<u32>, at: usize, origin: u32) {
    if list.len() <= at {
        list.resize(at + 1, NONE);
    }
    list[at] = origin;
}

impl Engine<'_> {
    /// Notes where the value that a local variable is about to get comes from.
    #[inline(always)]
    pub(super) fn note_local(&mut self, slot: u32, e: u32) {
        if self.origins.on {
            let origin = self.origin_of(e);
            self.origins.note(self.run.base + slot as usize, origin);
        }
    }

    /// The same for a global one.
    #[inline(always)]
    pub(super) fn note_global(&mut self, slot: u32, e: u32) {
        if self.origins.track != Track::None {
            let origin = self.origin_of(e);
            self.note_global_origin(slot, origin);
        }
    }

    pub(super) fn note_global_origin(&mut self, slot: u32, origin: u32) {
        if self.origins.track != Track::None {
            // A function that repeats its result would not do this again.
            self.vars.impure();
            put_at(&mut self.origins.global, slot as usize, origin);
        }
    }

    pub(super) fn origin_if_on(&mut self, e: u32) -> u32 {
        if self.origins.on { self.origin_of(e) } else { NONE }
    }

    /// Where the value of `e`, which was just evaluated, was written.
    #[inline(never)]
    pub(super) fn origin_of(&mut self, e: u32) -> u32 {
        let (local, global) = match self.ast.exprs[e as usize] {
            Expr::Local(slot) => (slot, NONE),
            Expr::Maybe(slot, global) => (slot, global),
            Expr::Global(slot) => (NONE, slot),
            Expr::Sight(id) => self.found_in_sight(id),
            _ => return e,
        };
        if self.ast.is_in_parens(e) {
            return e;
        }
        let at = if local == NONE { 0 } else { self.place_of(local) };
        let found = if local != NONE && !self.run.stack[at].is_undef() {
            if !self.origins.on {
                self.origins.missed = true;
            }
            self.origins.local.get(at)
        } else {
            if self.origins.track == Track::None {
                self.origins.missed = true;
            }
            let slot = self.vars.holder(&self.v, global);
            self.origins.global.get(slot as usize)
        };
        found.copied().filter(|&origin| origin != NONE).unwrap_or(e)
    }

    pub(super) fn origin_place(&self, origin: u32) -> Span {
        if origin & PLACE != 0 {
            return self.origins.places[(origin & !PLACE) as usize];
        }
        self.ast.outer_span(origin)
    }

    /// Where a value that comes out of the list `e` was written.
    #[cold]
    pub(super) fn written_at(&mut self, e: u32) -> Span {
        let origin = self.origin_of(e);
        self.origin_place(origin)
    }

    /// The map with the paths of its files.
    pub fn source_map(&self, map: Map) -> SourceMap {
        let sources = map.files.iter().map(|&path| self.files.source_map_url(&self.v, path)).collect();
        SourceMap { sources, mappings: map.mappings }
    }

    /// Tells the sheet that the next thing it prints is all or part of the
    /// statement `i`. `value` is where its value starts.
    #[inline(always)]
    pub(super) fn says_from(&mut self, i: u32, value: impl FnOnce(&mut Self, u32) -> u32) {
        if self.sheet.maps() {
            let start = self.ast.stmt_spans[i as usize].0;
            let value = value(self, start);
            self.sheet.comes_from(start, value);
        }
    }

    /// Where the text after the name of an at-rule starts, which itself starts
    /// at `at`.
    #[cold]
    pub(super) fn after_name(&mut self, at: u32) -> u32 {
        let rest = self.files.sources.after(at);
        let (mut i, mut open, mut escaped) = (1, 0, false);
        for c in rest.bytes().skip(1) {
            escaped = c == b'\\' && !escaped;
            match c {
                _ if escaped || rest.as_bytes()[i - 1] == b'\\' => {}
                b'{' => open += 1,
                b'}' => open -= 1,
                _ if open > 0 || c == b'#' || is_name(c) => {}
                _ => break,
            }
            i += 1;
        }
        at + (i + space(&rest[i..])) as u32
    }

    /// Where the first value in a selector starts, if one is all there is at
    /// both ends. To Dart Sass the rule starts there, not at the `#{`.
    pub(super) fn start_of_value(&self, sel: Tpl) -> Option<u32> {
        let parts = self.ast.parts(sel);
        let place = |part: u32| (part & EXPR != 0).then(|| self.ast.outer_span(part & !EXPR));
        let (first, last) = (place(*parts.first()?)?, place(*parts.last()?)?);
        let after = self.files.sources.after(last.1);
        let after = after[space(after)..].strip_prefix('}')?;
        after.starts_with(['{', '\n', '\r']).then_some(first.0)
    }

    /// What the compile must track if it has to run again for that.
    pub fn missed(&self) -> bool {
        self.origins.missed && self.origins.track != Track::All
    }
}

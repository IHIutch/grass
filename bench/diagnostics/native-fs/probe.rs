// Diagnostic for a single file compile on macOS. See the adjacent patch.
use std::cell::Cell;
use std::path::Path;

#[derive(Debug, Clone, Copy)]
pub enum Phase {
    Other,
    Resolve,
    Candidates,
    Canonical,
    List,
    Metadata,
    Read,
    Lex,
    Parse,
    Empty,
}

use Phase::*;
const PHASES: [Phase; 10] = [
    Other, Resolve, Candidates, Canonical, List, Metadata, Read, Lex, Parse, Empty,
];

#[derive(Clone, Copy)]
struct Timing {
    cpu: u64,
    wall: u64,
    intervals: u64,
}

const ZERO: Timing = Timing {
    cpu: 0,
    wall: 0,
    intervals: 0,
};

thread_local! {
    static PATHS: Cell<bool> = const { Cell::new(false) };
    static ACTIVE: Cell<Phase> = const { Cell::new(Other) };
    static LAST: Cell<Timing> = const { Cell::new(ZERO) };
    static TIME: [Cell<Timing>; PHASES.len()] = const { [const { Cell::new(ZERO) }; PHASES.len()] };
    static CALLS: [Cell<usize>; PHASES.len()] = const { [const { Cell::new(0) }; PHASES.len()] };
    static BYTES: [Cell<usize>; PHASES.len()] = const { [const { Cell::new(0) }; PHASES.len()] };
}

// Called from the allocation-only build. No allocation or formatting here.
pub fn allocation(size: usize) {
    let i = ACTIVE.get() as usize;
    CALLS.with(|counts| counts[i].set(counts[i].get() + 1));
    BYTES.with(|bytes| bytes[i].set(bytes[i].get() + size));
}

pub fn event(kind: &str, path: &Path) {
    if PATHS.get() {
        eprintln!("fs-path\t{kind}\t{}", path.display());
    }
}

fn now() -> Timing {
    extern "C" {
        fn clock_gettime_nsec_np(clock: i32) -> u64;
    }
    // Darwin CLOCK_THREAD_CPUTIME_ID. Includes kernel CPU, excludes waiting.
    Timing {
        cpu: unsafe { clock_gettime_nsec_np(16) },
        wall: unsafe { clock_gettime_nsec_np(4) }, // CLOCK_MONOTONIC_RAW
        intervals: 0,
    }
}

// Charge the interval since the last boundary to exactly one phase.
// In particular a read_dir miss inside find_import pauses Resolve.
#[inline(never)]
fn switch(next: Phase) -> Phase {
    let previous = ACTIVE.replace(next);
    let end = now();
    let start = LAST.replace(end);
    TIME.with(|totals| {
        let total = &totals[previous as usize];
        let mut t = total.get();
        t.cpu += end.cpu - start.cpu;
        t.wall += end.wall - start.wall;
        t.intervals += 1;
        total.set(t);
    });
    previous
}

pub(crate) struct Guard(Phase);

impl Drop for Guard {
    fn drop(&mut self) {
        switch(self.0);
    }
}

pub(crate) fn enter(phase: Phase) -> Guard {
    Guard(switch(phase))
}

pub fn start() {
    PATHS.set(std::env::var_os("GRASS_TRACE_PATHS").is_some());
    CALLS.with(|counts| counts[Other as usize].set(0));
    BYTES.with(|counts| counts[Other as usize].set(0));
    LAST.set(now());
}

pub fn finish() {
    switch(Empty);
    // Estimate the cost of one boundary in the same process.
    for _ in 0..10_000 {
        switch(Empty);
    }
    for phase in PHASES {
        let i = phase as usize;
        let Timing {
            cpu,
            wall,
            intervals,
        } = TIME.with(|totals| totals[i].get());
        let calls = CALLS.with(|counts| counts[i].get());
        let bytes = BYTES.with(|counts| counts[i].get());
        eprintln!("fs-phase\t{phase:?}\t{cpu}\t{wall}\t{intervals}\t{calls}\t{bytes}");
    }
}

//! Run in a disposable export with session.patch applied.
use grass_compiler::{from_path_with_loaded_files, Options, Session};
use std::{
    alloc::{GlobalAlloc, Layout},
    cell::RefCell,
    fs,
    path::Path,
    sync::atomic::{AtomicIsize, Ordering::Relaxed},
    time::Instant,
};

static LIVE: AtomicIsize = AtomicIsize::new(0);
const COUNT: bool = option_env!("COUNT_LIVE").is_some();

struct Meter;

#[global_allocator]
static GLOBAL: Meter = Meter;

// Separate builds. The timer never runs with allocation counting enabled.
// Live bytes count Rust requests, excluding allocator metadata and unused pages.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = mimalloc::MiMalloc.alloc(layout);
        if COUNT && !ptr.is_null() {
            LIVE.fetch_add(layout.size() as isize, Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        mimalloc::MiMalloc.dealloc(ptr, layout);
        if COUNT {
            LIVE.fetch_sub(layout.size() as isize, Relaxed);
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = mimalloc::MiMalloc.realloc(ptr, layout, size);
        if COUNT && !new.is_null() {
            LIVE.fetch_add(size as isize - layout.size() as isize, Relaxed);
        }
        new
    }
}

#[derive(Debug, Default)]
struct Diagnostics(RefCell<Vec<String>>);

impl grass_compiler::Logger for Diagnostics {
    fn debug(&self, loc: grass_compiler::codemap::SpanLoc, message: &str) {
        self.0.borrow_mut().push(format!("debug {loc} {message}"));
    }

    fn warn(&self, loc: grass_compiler::codemap::SpanLoc, message: &str) {
        self.0.borrow_mut().push(format!("warn {loc} {message}"));
    }
}

fn project(name: &str) {
    assert_eq!(
        fs::read_to_string(".parse-session-fixture").unwrap().trim(),
        name
    );
    let (entry, load, leaf, shadow, before, after) = match name {
        "uswds" => (
            "input.scss",
            "packages",
            "packages/uswds-elements/lib/_normalize.scss",
            "packages/uswds-global/uswds-elements/lib/_normalize.scss",
            "line-height: 1.15",
            "line-height: 1.25",
        ),
        "bootstrap" => (
            "scss/bootstrap.scss",
            "scss",
            "scss/mixins/_banner.scss",
            "scss/mixins/_banner.import.scss",
            "5.3.8",
            "5.3.9",
        ),
        _ => panic!("unknown project"),
    };
    let original = fs::read_to_string(leaf).unwrap();
    let edited = original.replacen(before, after, 1);
    assert_ne!(original, edited);
    let resized = format!("{edited}\n.probe {{ width: 1px; }}\n");
    assert!(!Path::new(shadow).exists());
    fs::create_dir_all(Path::new(shadow).parent().unwrap()).unwrap();

    let log = Diagnostics::default();
    let options = || {
        Options::default()
            .logger(&log)
            .dependency_tracking(true)
            .load_path(load)
    };
    let fresh = options();
    let reference = from_path_with_loaded_files(entry, &fresh).unwrap();
    assert!(!log.0.take().is_empty());
    println!("round,case,fresh_ns,session_ns,hits,misses,live_delta");
    let baseline = LIVE.load(Relaxed);
    let cache = Session::default();
    let cached = options().session(&cache);
    for round in 0..12 {
        if round != 0 && !COUNT {
            cache.clear();
        }
        for case in [
            "cold", "same", "edit", "shadow", "remove", "resize", "error", "repair",
        ] {
            if COUNT && round != 0 && case == "cold" {
                continue;
            }
            match case {
                "edit" => fs::write(leaf, &edited).unwrap(),
                "resize" => fs::write(leaf, &resized).unwrap(),
                "shadow" => fs::write(shadow, &original).unwrap(),
                "remove" => fs::remove_file(shadow).unwrap(),
                "error" => fs::write(leaf, "a {").unwrap(),
                "repair" => fs::write(leaf, &original).unwrap(),
                _ => (),
            }
            let compile = |opts| {
                let start = Instant::now();
                let result = from_path_with_loaded_files(entry, opts);
                let ns = start.elapsed().as_nanos();
                (ns, (result.map_err(|e| e.to_string()), log.0.take()))
            };
            let ((base, expected), (trial, actual)) = if round % 2 == 0 {
                (compile(&fresh), compile(&cached))
            } else {
                let first = compile(&cached);
                (compile(&fresh), first)
            };
            assert_eq!(expected, actual, "{case}");
            drop(actual);
            let (hits, misses) = cache.take_counts();
            if case == "error" {
                assert!(expected.0.is_err());
            } else {
                let (css, paths) = expected.0.as_ref().unwrap();
                assert_eq!(
                    paths.contains(&fs::canonicalize(leaf).unwrap()),
                    case != "shadow"
                );
                if case == "shadow" {
                    assert!(paths.contains(&fs::canonicalize(shadow).unwrap()));
                }
                assert_eq!(
                    *css == reference.0,
                    matches!(case, "cold" | "same" | "shadow" | "repair")
                );
                if case == "same" {
                    assert_eq!((hits, misses), (paths.len(), 0));
                }
            }
            drop(expected);
            println!(
                "{round},{case},{base},{trial},{hits},{misses},{}",
                LIVE.load(Relaxed) - baseline
            );
        }
    }
    drop(cached);
    drop(cache);
    eprintln!("after drop delta {}", LIVE.load(Relaxed) - baseline);
}

// As in #39, only the failing compile sees new identifiers in recovery mode.
fn identifiers(cached: bool, recovery: bool) {
    assert!(COUNT);
    let session = Session::default();
    let mut opts = Options::default();
    if cached {
        opts = opts.session(&session);
    }
    let run = |id| {
        let compile = |id, tail| {
            grass_compiler::from_string_with_file_name(
                format!("$probe-{id:05}: 1; a {{ b: $probe-{id:05}; }} {tail}"),
                "fixed.scss",
                &opts,
            )
        };
        if recovery {
            assert!(compile(id, "@error 'probe-failure';")
                .unwrap_err()
                .to_string()
                .contains("probe-failure"));
        }
        let css = compile(if recovery { 0 } else { id }, "").unwrap();
        assert!(css.contains("b: 1;"));
    };
    println!("cached={cached} recovery={recovery}");
    for _ in 0..100 {
        run(0);
    }
    let warm = LIVE.load(Relaxed);
    for batch in [0, 1, 1, 10001] {
        let before = LIVE.load(Relaxed);
        for i in 0..10000 {
            run(if batch == 0 { 0 } else { batch + i });
        }
        println!("batch={batch} delta={}", LIVE.load(Relaxed) - before);
    }
    session.clear();
    println!("after clear relative to warm={}", LIVE.load(Relaxed) - warm);
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    match args[1].as_str() {
        "fresh" | "cached" => identifiers(
            args[1] == "cached",
            args.get(2).is_some_and(|v| v == "recovery"),
        ),
        name => project(name),
    }
}

use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicIsize, Ordering},
};

struct CountingAllocator;

static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc_zeroed(layout);
        if !ptr.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        LIVE_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = System.realloc(ptr, layout, new_size);
        if !new_ptr.is_null() {
            LIVE_BYTES.fetch_add(
                new_size as isize - layout.size() as isize,
                Ordering::Relaxed,
            );
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[derive(Debug)]
struct VirtualFs {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl grass::Fs for VirtualFs {
    fn is_dir(&self, path: &Path) -> bool {
        path == Path::new("/virtual")
            || self
                .files
                .keys()
                .any(|file| file.parent().is_some_and(|parent| parent == path))
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "virtual probe file is missing"))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }
}

const USE_SOURCE: &str = "@use \"dep\" as dep;\na { value: dep.$value; }";
const IMPORT_SOURCE: &str = "@import \"dep\";\na { value: $value; }";
const PLAIN_SOURCE: &str = "a { value: 1px; }";
/// Exercises the arena-allocated AST payloads that owned heap data in #9:
/// destructuring `@each`, calculations, CSS `if()`, color literals, and
/// `@supports` operators. `@forward` filters have their own cases.
const ARENA_PAYLOAD_SOURCE: &str = "@each $k, $v in (a: 1, b: 2) { .x-#{$k} { w: $v; } }
a {
  b: calc(1px + 2%);
  c: clamp(1px, 2vw, 3px);
  d: #abc;
  e: red;
  f: if(media(width > 1px): 1px; else: 2px);
  g: calc(1px + #{'2px'});
}
@supports (a: b) and (c: d) { x { y: z; } }
@supports (a: b) or (not (c: d)) { x { y: z; } }
";

fn virtual_fs(file_name: &str) -> VirtualFs {
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from(format!("/virtual/{file_name}")),
        b"$value: 1px;".to_vec(),
    );
    VirtualFs { files }
}

fn compile_original(iteration: usize, use_rule: bool, partial: bool, unique_name: bool) {
    let file_name = if partial { "_dep.scss" } else { "dep.scss" };
    let source = if use_rule { USE_SOURCE } else { IMPORT_SOURCE };
    let fs = virtual_fs(file_name);
    let options = grass::Options::default().fs(&fs).load_path("/virtual");
    let entry = if unique_name {
        format!("/virtual/entry-{iteration}.scss")
    } else {
        "/virtual/entry.scss".to_owned()
    };
    if unique_name {
        let _ = grass::from_string_with_url_and_source_map(source.to_owned(), &entry, &options);
    } else {
        let _ = grass::from_string(source.to_owned(), &options);
    }
}

fn compile_use_variant(source: &str, load_path: bool, emit_css: bool) {
    let fs = virtual_fs("dep.scss");
    let options = if load_path {
        grass::Options::default().fs(&fs).load_path("/virtual")
    } else {
        grass::Options::default().fs(&fs)
    };
    let source = if emit_css {
        source
    } else {
        "@use \"dep\" as dep;"
    };
    let _ = grass::from_string(source.to_owned(), &options);
}

fn callable_fs() -> VirtualFs {
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("/virtual/_fns.scss"),
        b"$v: 1; @function f() { @return 1; } @mixin m { x: y; }".to_vec(),
    );
    files.insert(
        PathBuf::from("/virtual/_dep.scss"),
        b"@function f() { @return 1; } @mixin m() { x: f(); }".to_vec(),
    );
    files.insert(
        PathBuf::from("/virtual/_broken.scss"),
        b"@function f() { @return 1; } @mixin m { x: y; } a { b: $undefined; }".to_vec(),
    );
    for (name, directive) in [
        ("if", "@if true { @error \"boom\"; }"),
        ("each", "@each $i in 1 { @error \"boom\"; }"),
        ("for", "@for $i from 1 through 1 { @error \"boom\"; }"),
    ] {
        files.insert(
            PathBuf::from(format!("/virtual/_broken-{name}.scss")),
            format!(".test {{ @function f() {{ @return 1; }} x: f(); {directive} }}").into_bytes(),
        );
    }
    VirtualFs { files }
}

/// Compiles `source` against a module that declares a function and a mixin,
/// asserting whether the compile succeeds.
fn compile_with_callables(source: &str, expect_ok: bool) {
    let fs = callable_fs();
    let options = grass::Options::default()
        .fs(&fs)
        .load_path("/virtual")
        .quiet(true);
    let result = grass::from_string(source.to_owned(), &options);
    assert_eq!(result.is_ok(), expect_ok, "{source}: {result:?}");
}

// Run one case per process so previous cases cannot pre-fill the thread's
// interner. Only the first compile of a recovery pair can introduce a name.
fn run_identifiers(case: &str) {
    let (unique, recovery) = match case {
        "stable" => (false, false),
        "unique" => (true, false),
        "stable-recovery" => (false, true),
        "unique-recovery" => (true, true),
        _ => panic!("expected stable, unique, stable-recovery or unique-recovery"),
    };
    let fs = callable_fs();
    let options = grass::Options::default()
        .fs(&fs)
        .load_path("/virtual")
        .quiet(true);
    let compile = |id: usize, fail: bool| {
        let tail = if fail { "@error probe-failure;" } else { "" };
        let source =
            format!("@use 'fns'; $probe-{id:05}: fns.f(); a {{ b: $probe-{id:05}; }} {tail}");
        grass::from_string_with_url_and_source_map(source, "/virtual/entry.scss", &options)
    };
    let expected = compile(0, false).unwrap();
    assert!(expected.0.contains("b: 1;"));
    let iteration = |id| {
        let result = if recovery {
            let error = compile(id, true).unwrap_err();
            assert!(
                matches!(error.kind(), grass::ErrorKind::ParseError {message, ..} if message == "probe-failure")
            );
            compile(0, false)
        } else {
            compile(id, false)
        };
        assert_eq!(result.unwrap().0, expected.0);
    };
    for _ in 0..100 {
        iteration(0);
    }

    const N: usize = 10_000;
    let batch = |start| {
        for id in start..start + N {
            iteration(if unique { id } else { 0 });
        }
        LIVE_BYTES.load(Ordering::Relaxed)
    };
    // Defer all printing until after sampling to exclude stdout initialization.
    let warm = LIVE_BYTES.load(Ordering::Relaxed);
    let first = batch(1);
    let replay = batch(1);
    let second = batch(N + 1);
    for (phase, before, after) in [
        ("first", warm, first),
        ("replay", first, replay),
        ("second", replay, second),
    ] {
        let delta = after - before;
        println!(
            "{case} {phase}: iterations={N} before={before} after={after} delta={delta} bytes, per_iteration={:.3}",
            delta as f64 / N as f64
        );
    }
}

fn compile_arena_payloads() {
    compile_with_callables(ARENA_PAYLOAD_SOURCE, true);
}

fn compile_bare() {
    let _ = grass::from_string(PLAIN_SOURCE.to_owned(), &grass::Options::default());
}

fn compile_fs_only() {
    let fs = virtual_fs("dep.scss");
    let options = grass::Options::default().fs(&fs);
    let _ = grass::from_string(PLAIN_SOURCE.to_owned(), &options);
}

fn compile_load_path_only() {
    let options = grass::Options::default().load_path("/virtual");
    let _ = grass::from_string(PLAIN_SOURCE.to_owned(), &options);
}

fn compile_builtin_use() {
    let _ = grass::from_string(
        "@use \"sass:math\"; a { value: 1px; }".to_owned(),
        &grass::Options::default(),
    );
}

// A saved callback argument must keep the arena live past teardown, then
// release it when the last external value drops, including after errors.
fn compile_with_saved_callable(fail: bool) {
    use grass::sass_value::Value;

    thread_local! {
        static SAVED: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
    }

    let options = grass::Options::default()
        .add_custom_fn_with_signature("save($value)", |mut args, _| {
            SAVED.set(Some(args.get_err(0, "value")?));
            Ok(Value::True)
        })
        .unwrap();
    let tail = if fail { "@error 'stop';" } else { "" };
    let source = format!(
        "@use 'sass:meta'; @mixin paint {{ color: red; }}
         $x: save(meta.get-mixin('paint')); {tail}"
    );
    assert_eq!(grass::from_string(source, &options).is_err(), fail);
    drop(SAVED.take().expect("callback retained the mixin"));
}

fn run_case(name: &str, mut compile: impl FnMut(usize)) -> isize {
    for iteration in 0..100 {
        compile(iteration);
    }
    let before = LIVE_BYTES.load(Ordering::Relaxed);
    for iteration in 0..10_000 {
        compile(iteration);
    }
    let after = LIVE_BYTES.load(Ordering::Relaxed);
    let delta = after - before;
    let per_compile = delta as f64 / 10_000.0;
    println!("{name}: delta={delta} bytes, per_compile={per_compile:.3}");
    delta
}

/// Real-project mode: `LEAK_PROBE_ENTRY=<file> [LEAK_PROBE_LOAD_PATH=<dir>]`.
/// Few iterations on purpose (heavy compiles); reports retained bytes per
/// compile after a warm-up.
fn run_entry(entry: &str) -> isize {
    let load_path = std::env::var("LEAK_PROBE_LOAD_PATH").ok();
    let compile = || {
        let mut options = grass::Options::default().quiet(true);
        if let Some(load_path) = &load_path {
            options = options.load_path(load_path);
        }
        grass::from_path(entry, &options).expect("entry must compile");
    };
    for _ in 0..3 {
        compile();
    }
    let iterations = 10;
    let before = LIVE_BYTES.load(Ordering::Relaxed);
    for _ in 0..iterations {
        compile();
    }
    let delta = LIVE_BYTES.load(Ordering::Relaxed) - before;
    println!(
        "{entry}: delta={delta} bytes, per_compile={:.0}",
        delta as f64 / f64::from(iterations)
    );
    delta
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--identifiers") {
        assert_eq!(std::env::args().len(), 3, "expected one identifier case");
        run_identifiers(&std::env::args().nth(2).unwrap());
        return;
    }
    let check = std::env::args().any(|arg| arg == "--check");
    if let Ok(entry) = std::env::var("LEAK_PROBE_ENTRY") {
        let delta = run_entry(&entry);
        assert!(!check || delta <= 0, "{entry} retained {delta} bytes");
        return;
    }
    if check {
        // Fixed inputs only. Warm the interner and both error and success
        // paths before counting. Each invocation drops the result or error.
        let arena = run_case("arena_payloads", |_| compile_arena_payloads());
        let recovery = run_case("module_error_then_success", |_| {
            compile_with_callables(r#"@use "broken";"#, false);
            compile_with_callables(r#"@use "fns"; a { b: fns.f(); @include fns.m; }"#, true);
        });
        assert!(
            arena <= 0 && recovery <= 0,
            "warmed compiles retained memory"
        );
        return;
    }
    run_case("arena_payloads", |_| compile_arena_payloads());
    run_case("saved_callable", |_| compile_with_saved_callable(false));
    run_case("saved_callable_after_error", |_| {
        compile_with_saved_callable(true)
    });
    // A callable's closure shares the scope map that stores it (#9).
    run_case("root_callables", |_| {
        compile_with_callables(
            "@function g() { @return 1; } @mixin n { a: g(); } b { @include n; }",
            true,
        )
    });
    run_case("module_callables", |_| {
        compile_with_callables("@use \"fns\"; a { b: fns.f(); @include fns.m; }", true)
    });
    run_case("function_value_in_variable", |_| {
        compile_with_callables(
            "@use \"sass:meta\"; @function g() { @return 1; } $h: meta.get-function(g); a { b: meta.call($h); }",
            true,
        )
    });
    // Failed compiles must tear the module graph down as well (#9).
    run_case("failed_compile_with_module", |_| {
        compile_with_callables("@use \"fns\"; a { b: fns.f(); c: $undefined; }", false)
    });
    run_case("failed_compile_inside_used_module", |_| {
        compile_with_callables("@use \"fns\"; @use \"broken\";", false)
    });
    // Callables declared in a nested scope outlive it through their closure.
    run_case("nested_function", |_| {
        compile_with_callables(".test { @function f() { @return 1; } x: f(); }", true)
    });
    run_case("nested_mixin", |_| {
        compile_with_callables(".test { @mixin m { x: y; } @include m; }", true)
    });
    run_case("nested_import_callables", |_| {
        compile_with_callables("a { @import \"dep\"; @include m(); }", true)
    });
    run_case("forward_prefix", |_| {
        compile_with_callables("@forward \"dep\" as pref-*;", true)
    });
    run_case("forward_show", |_| {
        compile_with_callables("@forward \"dep\" show f, m;", true)
    });
    run_case("forward_hide", |_| {
        compile_with_callables("@forward \"dep\" hide f;", true)
    });
    // An error inside a control directive must still exit its scope, or the
    // enclosing rule pops the wrong frame and strands its callables (#9).
    for name in ["if", "each", "for"] {
        run_case(&format!("failed_compile_inside_{name}"), |_| {
            compile_with_callables(&format!("@use \"broken-{name}\";"), false)
        });
    }
    run_case("failed_compile_inside_import", |_| {
        compile_with_callables("@function g() { @return 1; } @import \"broken\";", false)
    });
    run_case("original_use_same_explicit", |iteration| {
        compile_original(iteration, true, false, false)
    });
    run_case("bare_from_string", |_| compile_bare());
    run_case("fs_only", |_| compile_fs_only());
    run_case("load_path_only", |_| compile_load_path_only());
    run_case("builtin_use", |_| compile_builtin_use());
    run_case("original_import_same_explicit", |iteration| {
        compile_original(iteration, false, false, false)
    });
    run_case("original_use_same_partial", |iteration| {
        compile_original(iteration, true, true, false)
    });
    run_case("original_import_same_partial", |iteration| {
        compile_original(iteration, false, true, false)
    });
    run_case("original_use_unique_explicit", |iteration| {
        compile_original(iteration, true, false, true)
    });
    run_case("original_import_unique_explicit", |iteration| {
        compile_original(iteration, false, false, true)
    });
    run_case("use_direct_path_no_load_path", |_| {
        compile_use_variant(
            "@use \"/virtual/dep.scss\" as dep; a { value: dep.$value; }",
            false,
            true,
        )
    });
    run_case("use_load_path_no_css", |_| {
        compile_use_variant("@use \"dep\" as dep;", true, false)
    });
}

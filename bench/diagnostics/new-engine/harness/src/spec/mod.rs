//! Compares the engine with what sass-spec expects of Dart Sass. The score is
//! how many cases pass: the expected CSS or error, with the expected warnings.
//! Refusals count as failures.
//!
//! It also finds what must never happen, whatever the score: anything wrong
//! that is not a refusal.
//!
//! sass-spec overlooks blank lines, compressed CSS and source maps. So a case
//! that passes must also give the same bytes as Dart Sass did for
//! gates/expected.mjs, in both styles.

pub mod cases;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::{Mutex, atomic::Ordering::Relaxed},
    time::Instant,
};

use crate::{Input, Mode, projects::mappings};
use cases::Cases;

/// What Dart Sass gave, by path: the CSS and the map, expanded and compressed.
const EXACT: &str = "target/expected-spec/exact";

/// These have a mapping more or fewer than with Dart Sass.
const OTHER_MAPS: [&str; 3] = [
    "css/comment/sourcemap/between_loads",
    "directives/forward/member/import/import_to_forward/nested/variable_use",
    "directives/forward/member/import/precedence/nested",
];

/// The list of cases that passed before.
const PASSING: &str = "gates/spec-passing.txt";

/// How a case ended.
struct Outcome {
    passes: bool,
    kind: &'static str,
    note: String,
}

/// Newlines as sass-spec compares them.
fn normalize(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    for c in css.replace("\r\n", "\n").trim_end_matches('\n').chars() {
        if c != '\n' || !out.ends_with('\n') {
            out.push(c);
        }
    }
    if out.trim().is_empty() { String::new() } else { out + "\n" }
}

/// A message as sass-spec compares it: without the directory of its input.
fn normalize_message(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = &normalize(text)[..];
    while let Some(at) = rest.find("input.s") {
        let (before, name) = rest.split_at(at);
        let path = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/');
        out.push_str(before.trim_end_matches(path));
        out.push_str(&name[..7]);
        rest = &name[7..];
    }
    (out + rest).trim_end_matches('\n').to_owned()
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").to_owned()
}

fn judge(input: &Input, cases: &Cases, root: &Path, case: &Path) -> Outcome {
    let run = || std::panic::catch_unwind(AssertUnwindSafe(|| input.answer_of(case, case.parent().unwrap())));
    let mut messages = String::new();
    let ours = run().map(|answer| {
        messages = answer.messages.iter().flat_map(|m| [m, "\n"]).collect();
        answer.css
    });
    // What Dart Sass prints next to the CSS.
    let warned = |wanted: &str| {
        let (wanted, got) = (normalize_message(wanted), normalize_message(&messages));
        (wanted != got).then(|| format!("\n--- wanted\n{wanted}\n--- got\n{got}"))
    };
    let outcome = |passes, kind, note| Outcome { passes, kind, note };
    let judged = match (ours, cases.expected(case, "output.css")) {
        (Err(p), _) => {
            let text = p.downcast_ref::<String>().cloned();
            let text = text.or(p.downcast_ref::<&str>().map(|s| s.to_string()));
            outcome(false, "PANIC", text.unwrap_or_default())
        }
        (Ok(Err(e)), _) if e.starts_with("unsupported") => outcome(false, "refused", first_line(&e)),
        (Ok(Ok(css)), Some(wanted)) if normalize(&css) == normalize(wanted) => {
            match warned(cases.expected(case, "warning").unwrap_or("")) {
                Some(other) => outcome(false, "OTHER WARNINGS", other),
                None => outcome(true, "same CSS", String::new()),
            }
        }
        (Ok(Ok(css)), Some(wanted)) => {
            outcome(false, "DIFFERENT CSS", crate::first_difference(&normalize(wanted), &normalize(&css)))
        }
        (Ok(Ok(_)), None) => {
            outcome(false, "ACCEPTS INVALID INPUT", first_line(cases.expected(case, "error").unwrap()))
        }
        (Ok(Err(e)), Some(_)) => outcome(false, "REJECTS VALID INPUT", first_line(&e)),
        (Ok(Err(e)), None) => {
            let wanted = normalize_message(cases.expected(case, "error").unwrap());
            // Warnings come first.
            let (warnings, wanted) = wanted.split_at(wanted.find("Error: ").unwrap_or(0));
            let e = normalize_message(&e);
            if let Some(other) = warned(warnings) {
                outcome(false, "OTHER WARNINGS", other)
            } else if e == wanted {
                outcome(true, "same error", first_line(&e))
            } else {
                outcome(false, "OTHER ERROR", format!("\n--- wanted\n{wanted}\n--- got\n{e}"))
            }
        }
    };
    if !judged.passes && judged.kind != "refused" && cases.option(root, case, &[":todo:", ":ignore_for:"]) {
        return Outcome { kind: "Dart Sass fails too", ..judged };
    }
    judged
}

/// How a case differs from `exact`, if it does.
fn differs(input: &Input, root: &Path, case: &Path, exact: &HashMap<PathBuf, [String; 4]>) -> Option<String> {
    let name = case.strip_prefix(root).unwrap();
    let [css, map, short_css, short_map] = exact.get(name)?;
    // Colors that are far out of range differ in the last digits, and the npm
    // package of Dart Sass differs from its program for powers of one.
    let color = name.starts_with("core_functions/color");
    let digits = |css: &str| css.replace(|c: char| c.is_ascii_digit() || c == '.', "");
    if name.starts_with("core_functions/math/pow") {
        return None;
    }
    for (css, map, compressed) in [(css, map, false), (short_css, short_map, true)] {
        let answer = input.answer_as(case, case.parent().unwrap(), Mode::Map, compressed);
        let ours = answer.css.unwrap_or_default();
        if ours != *css && !(color && digits(&ours) == digits(css)) {
            return Some(crate::first_difference(css, &ours));
        }
        let ours = answer.map.replace(&format!("{}/", root.to_str().unwrap()), "");
        if ours != *map
            && mappings(&ours) != mappings(map)
            && !OTHER_MAPS.iter().any(|name| case.parent().unwrap().ends_with(name))
        {
            return Some(crate::first_difference(&mappings(map), &mappings(&ours)));
        }
    }
    None
}

/// Writes every stylesheet to a directory, for Dart Sass.
pub fn unpack(root: &Path, to: &Path) {
    let mut input = Input::default();
    let cases = Cases::collect(root, &mut input);
    for (path, text) in &input.grass.files {
        let path = to.join(path.strip_prefix(root).unwrap());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    cases.all.iter().for_each(|c| println!("{}", c.path.strip_prefix(root).unwrap().display()));
}

/// `root` is the `spec` directory and `filter` picks cases by path. `list`
/// also lists the cases that are not wrong, or updates the list of those that
/// pass, or ends at the first case that does not. Returns whether nothing is
/// wrong and no case got lost.
pub fn run(root: &Path, mut input: Input, filter: &str, list: &str) -> bool {
    input.mode = Mode::Verbose;
    input.load_paths = vec![root.to_str().unwrap().to_owned()];
    let mut cases = Cases::collect(root, &mut input);
    if list == "names" {
        cases.all.iter().for_each(|c| println!("{}", c.name));
        return true;
    }
    cases.all.retain(|c| c.path.to_str().unwrap().contains(filter));
    let exact = std::fs::read_to_string(EXACT).expect("run gates/expected.mjs first");
    let exact = exact.split_terminator('\x1e').map(|case| {
        let mut parts = case.split('\x1f');
        (PathBuf::from(parts.next().unwrap()), std::array::from_fn(|_| parts.next().unwrap().to_owned()))
    });
    let exact = exact.collect();
    let next = Mutex::new(cases.all.iter());
    // (case, start) per worker, for the watchdog.
    let current = Mutex::new(vec![None; 6]);
    let left = std::sync::atomic::AtomicUsize::new(6);
    let results = Mutex::new(BTreeMap::<&str, Vec<String>>::new());
    let passing = Mutex::new(BTreeSet::<&str>::new());
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while left.load(Relaxed) > 0 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                for (case, start) in current.lock().unwrap().iter().flatten() {
                    if Instant::elapsed(start).as_secs() > 5 {
                        println!("[HANGS] {case}");
                        std::process::exit(1);
                    }
                }
            }
        });
        for worker in 0..6 {
            let (next, current, results, passing, left) = (&next, &current, &results, &passing, &left);
            let (input, cases, exact) = (&input, &cases, &exact);
            let work = move || loop {
                let Some(case) = next.lock().unwrap().next() else {
                    current.lock().unwrap()[worker] = None;
                    left.fetch_sub(1, Relaxed);
                    break;
                };
                current.lock().unwrap()[worker] = Some((&case.name, Instant::now()));
                let mut outcome = judge(input, cases, root, &case.path);
                if let Some(note) =
                    Some(&case.path).filter(|_| outcome.passes).and_then(|path| differs(input, root, path, exact))
                {
                    outcome = Outcome { passes: false, kind: "OTHER BYTES", note };
                }
                let Outcome { passes, kind, note } = outcome;
                if !passes && list == "first" {
                    std::process::exit(1);
                }
                if passes {
                    passing.lock().unwrap().insert(&case.name);
                }
                results.lock().unwrap().entry(kind).or_default().push(format!("{}: {note}", case.name));
            };
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work).unwrap();
        }
    });
    let mut right = true;
    let results = results.into_inner().unwrap();
    for (kind, found) in &results {
        let wrong = kind.chars().all(|c| c.is_uppercase() || c == ' ');
        right &= !wrong;
        if wrong || list == "all" {
            let mut found = found.clone();
            found.sort();
            for l in found {
                println!("[{kind}] {l}");
            }
        }
    }
    let passing = passing.into_inner().unwrap();
    if list == "update" && filter.is_empty() {
        std::fs::write(PASSING, passing.iter().flat_map(|name| [name, "\n"]).collect::<String>()).unwrap();
    }
    let before = std::fs::read_to_string(PASSING).unwrap_or_default();
    let ran: BTreeSet<&str> = cases.all.iter().map(|c| &c.name[..]).collect();
    for name in before.lines().filter(|name| ran.contains(name) && !passing.contains(name)) {
        println!("[LOST] {name}");
        right = false;
    }
    for (kind, found) in &results {
        println!("{:6} {kind}", found.len());
    }
    println!("{}/{} passed", passing.len(), cases.all.len());
    right
}

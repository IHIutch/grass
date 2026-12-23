//! Compares the engine with what sass-spec expects of Dart Sass. The score is
//! how many cases pass: the expected CSS with the expected warnings, or an
//! error that is not a refusal where one is expected. Refusals count as
//! failures.
//!
//! It also finds what must never happen, whatever the score: wrong CSS,
//! accepting invalid input or rejecting valid input.

mod cases;

use std::{
    collections::{BTreeMap, BTreeSet},
    panic::AssertUnwindSafe,
    path::Path,
    sync::{atomic::Ordering::Relaxed, Mutex},
    time::Instant,
};

use crate::{Input, Mode};
use cases::Cases;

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

/// The one case where Dart Sass 1.101.0 leaves out a blank line that Grass
/// prints. The expected CSS doesn't show it, because sass-spec ignores them.
const GRASS_KEEPS_BLANK_LINES: &str = "css/custom_properties/indentation";

fn judge(input: &Input, cases: &Cases, root: &Path, case: &Path) -> Outcome {
    let paths = [root.to_str().unwrap().to_owned()];
    let entry = case.to_str().unwrap();
    let run = |engine| std::panic::catch_unwind(AssertUnwindSafe(|| input.compile_entry(engine, entry, &paths)));
    let mut messages = String::new();
    let ours = run("new").map(|answer| {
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
        (Ok(Ok(css)), Some(wanted)) if normalize(&css) == normalize(wanted) => match run("grass").map(|g| g.css) {
            _ if warned(cases.expected(case, "warning").unwrap_or("")).is_some() => {
                outcome(false, "OTHER WARNINGS", warned(cases.expected(case, "warning").unwrap_or("")).unwrap())
            }
            // Where Grass gives the expected CSS, its blank lines count too.
            Ok(Ok(g)) if g != css && normalize(&g) == normalize(wanted) && !entry.contains(GRASS_KEEPS_BLANK_LINES) => {
                outcome(true, "DIFFERENT BLANK LINES", crate::first_difference(&g, &css))
            }
            _ => outcome(true, "same CSS", String::new()),
        },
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
            } else if first_line(&e) == first_line(wanted) {
                outcome(true, "same error elsewhere", format!("\n--- wanted\n{wanted}\n--- got\n{e}"))
            } else {
                outcome(true, "other error", format!("\n--- wanted\n{wanted}\n--- got\n{e}"))
            }
        }
    };
    if !judged.passes && judged.kind != "refused" && cases.option(root, case, &[":todo:", ":ignore_for:"]) {
        return Outcome { kind: "Dart Sass fails too", ..judged };
    }
    judged
}

/// `root` is the `spec` directory and `filter` picks cases by path. `list`
/// also lists the cases that are not wrong, or updates the list of those that
/// pass. Returns whether nothing is wrong and no case got lost.
pub fn run(root: &Path, mut input: Input, filter: &str, list: &str) -> bool {
    input.mode = Mode::Verbose;
    let mut cases = Cases::collect(root, &mut input);
    if list == "names" {
        cases.all.iter().for_each(|c| println!("{}", c.name));
        return true;
    }
    cases.all.retain(|c| c.path.to_str().unwrap().contains(filter));
    let next = Mutex::new(cases.all.iter());
    // (case, start) per worker, for the watchdog.
    let current = Mutex::new(vec![None; 6]);
    let left = std::sync::atomic::AtomicUsize::new(6);
    let results = Mutex::new(BTreeMap::<&str, Vec<String>>::new());
    let passing = Mutex::new(BTreeSet::<&str>::new());
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|scope| {
        scope.spawn(|| while left.load(Relaxed) > 0 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for (case, start) in current.lock().unwrap().iter().flatten() {
                if Instant::elapsed(start).as_secs() > 5 {
                    println!("[HANGS] {case}");
                    std::process::exit(1);
                }
            }
        });
        for worker in 0..6 {
            let (next, current, results, passing, left) = (&next, &current, &results, &passing, &left);
            let (input, cases) = (&input, &cases);
            let work = move || loop {
                let Some(case) = next.lock().unwrap().next() else {
                    current.lock().unwrap()[worker] = None;
                    left.fetch_sub(1, Relaxed);
                    break;
                };
                current.lock().unwrap()[worker] = Some((&case.name, Instant::now()));
                let Outcome { passes, kind, note } = judge(input, cases, root, &case.path);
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

//! Runs every sass-spec case and compares it with what sass-spec expects of
//! Dart Sass. What matters is that the new engine never guesses: a case may
//! give the expected CSS, fail where an error is expected, or be reported as
//! unsupported. Anything else is a bug.
//!
//! Like sass-spec's own runner this ignores blank lines in CSS. Where Grass
//! gives the expected CSS, its blank lines are compared too.

use std::{
    collections::{BTreeMap, HashMap},
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Mutex},
    time::Instant,
};

use crate::{add, load, Input};

/// The text of every file that says what a case must give.
type Expected = HashMap<PathBuf, String>;

const OPTIONS: &str = "options.yml";
const EXPECTED: [&str; 4] = ["output-dart-sass.css", "error-dart-sass", "output.css", "error"];

/// The CSS, or the first line of the error, that a case must give.
fn expected(all: &Expected, case: &str) -> Option<Result<String, String>> {
    EXPECTED.iter().find_map(|name| {
        let text = all.get(&Path::new(case).with_file_name(name))?;
        Some(if name.starts_with("output") {
            Ok(squeeze(text))
        } else {
            Err(text.lines().find_map(|l| l.strip_prefix("Error: ")).unwrap_or("").to_owned())
        })
    })
}

/// Whether sass-spec says that Dart Sass does not pass the case.
fn not_yet(all: &Expected, root: &Path, case: &str) -> bool {
    let above = Path::new(case).ancestors().skip(1).take_while(|p| p.starts_with(root));
    above.filter_map(|dir| all.get(&dir.join(OPTIONS))).any(|text| {
        let mut key = "";
        text.lines().any(|line| {
            if !line.trim_start().starts_with('-') {
                key = line.trim_end();
            }
            matches!(key, ":todo:" | ":ignore_for:") && line.trim() == "- dart-sass"
        })
    })
}

/// Drops blank lines.
fn squeeze(css: &str) -> String {
    css.lines().filter(|l| !l.is_empty()).flat_map(|l| [l, "\n"]).collect()
}

/// Adds the files of an archive under the directory it stands for.
fn unpack(input: &mut Input, file: &Path, cases: &mut Vec<String>, expected: &mut Expected) {
    let dir = file.with_extension("");
    let text = std::fs::read_to_string(file).unwrap();
    let mut parts = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if let Some(name) = line.strip_prefix("<===>") {
            parts.push((name.trim().to_owned(), at, at + line.len()));
        }
        at += line.len();
    }
    for (i, (name, _, start)) in parts.iter().enumerate() {
        let end = parts.get(i + 1).map_or(text.len(), |p| p.1);
        if name.is_empty() {
            continue;
        }
        let body = &text[*start..end];
        let body = if i + 1 < parts.len() { body.strip_suffix('\n').unwrap_or(body) } else { body };
        let path = dir.join(name);
        for parent in path.ancestors().skip(1).take_while(|p| p.starts_with(&dir)) {
            input.grass.dirs.insert(parent.to_path_buf());
        }
        if path.file_name().is_some_and(|n| n == OPTIONS || EXPECTED.iter().any(|e| n == *e)) {
            expected.insert(path.clone(), body.to_owned());
        }
        if [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e)) {
            add(input, &path, body.as_bytes().to_vec());
        }
        if name == "input.scss" || name.ends_with("/input.scss") {
            cases.push(path.to_str().unwrap().to_owned());
        }
    }
}

/// `root` is the `spec` directory; `filter` picks cases by path. Returns
/// whether the new engine was never wrong.
pub fn run(root: &Path, mut input: Input, filter: &str, verbose: bool) -> bool {
    let mut cases = Vec::new();
    let mut results = Expected::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "hrx") {
                unpack(&mut input, &path, &mut cases, &mut results);
            } else if path.ends_with("input.scss") {
                cases.push(path.to_str().unwrap().to_owned());
            } else if path.file_name().is_some_and(|n| n == OPTIONS || EXPECTED.iter().any(|e| n == *e)) {
                results.insert(path.clone(), std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let wanted = results;
    load(root, &mut input);
    cases.retain(|c| c.contains(filter));
    cases.sort();
    let next = Mutex::new(cases.iter());
    // (case, start) per worker, for the watchdog.
    let current = Mutex::new(vec![None; 6]);
    let left = std::sync::atomic::AtomicUsize::new(6);
    let results = Mutex::new(BTreeMap::<&str, Vec<String>>::new());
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
            let (next, current, results, left, input) = (&next, &current, &results, &left, &input);
            let wanted = &wanted;
            let work = move || loop {
                let Some(case) = next.lock().unwrap().next() else {
                    current.lock().unwrap()[worker] = None;
                    left.fetch_sub(1, Relaxed);
                    break;
                };
                current.lock().unwrap()[worker] = Some((case.clone(), Instant::now()));
                let paths = [root.to_str().unwrap().to_owned()];
                let short = case.strip_prefix(root.to_str().unwrap()).unwrap().trim_end_matches("/input.scss");
                let new = std::panic::catch_unwind(AssertUnwindSafe(|| input.compile_entry("new", case, &paths)));
                let grass = std::panic::catch_unwind(AssertUnwindSafe(|| input.compile_entry("grass", case, &paths)));
                let grass = grass.unwrap_or_else(|_| Err("panics".to_owned()));
                let first = |e: &str| e.lines().next().unwrap_or("").to_owned();
                let (kind, note) = match (new, expected(wanted, case)) {
                    (Err(p), _) => {
                        let text = p.downcast_ref::<String>().cloned();
                        ("PANIC", text.or(p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
                    }
                    (_, None) => ("nothing expected", String::new()),
                    _ if not_yet(wanted, root, case) => ("Dart Sass fails", String::new()),
                    (Ok(Err(e)), _) if e.starts_with("unsupported") => ("unsupported", first(&e)),
                    (Ok(Ok(a)), Some(Ok(b))) if squeeze(&a) == b => match grass {
                        Ok(g) if g != a && squeeze(&g) == b => ("DIFFERENT BLANK LINES", crate::first_difference(&g, &a)),
                        _ => ("same", String::new()),
                    },
                    (Ok(Ok(a)), Some(Ok(b))) => ("DIFFERENT CSS", crate::first_difference(&b, &squeeze(&a))),
                    (Ok(Err(a)), Some(Err(b))) => {
                        let a = first(&a);
                        if a.split(" (line").next() == Some(&b) { ("same error", a) } else { ("other error", format!("{a} | {b}")) }
                    }
                    (Ok(Ok(_)), Some(Err(e))) => ("ACCEPTS INVALID INPUT", e),
                    (Ok(Err(e)), Some(Ok(_))) => ("REJECTS VALID INPUT", first(&e)),
                };
                results.lock().unwrap().entry(kind).or_default().push(format!("{short}: {note}"));
            };
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work).unwrap();
        }
    });
    let results = results.into_inner().unwrap();
    let mut right = true;
    for (kind, list) in &results {
        let wrong = kind.chars().all(|c| c.is_uppercase() || c == ' ');
        right &= !wrong;
        if wrong || verbose {
            let mut list = list.clone();
            list.sort();
            for l in list {
                println!("[{kind}] {l}");
            }
        }
    }
    println!("{} cases", cases.len());
    for (kind, list) in &results {
        println!("{:6} {kind}", list.len());
    }
    right
}

//! Compiles projects again after an edit: how long that takes, and whether it
//! gives the same as a whole compile.

use std::collections::HashSet;
use std::time::Instant;

use crate::{Input, Mode, edits, projects, usage, vite::Vite};
use edits::Edit;
use new_engine::{Edits, Failure, FileTree, Options, Output, Work};

/// A project that is compiled again and again.
struct Project<'p> {
    tree: FileTree,
    entry: &'p str,
    options: Options<'p>,
    /// Loads all files but the entry, if there is one.
    importer: Option<&'p Vite<'p>>,
}

impl Project<'_> {
    fn with<T>(input: &Input, importer: bool, f: impl FnOnce(Project) -> T) -> T {
        input.with_options(|tree, entry, options| {
            let vite = Vite::new(&input.grass.files, &input.load_paths);
            let options = Options { style: options.style.clone(), ..*options };
            if !importer {
                return f(Project { tree: tree.clone(), entry, options, importer: None });
            }
            let mut tree = FileTree::default();
            tree.insert(entry.to_owned(), input.grass.files[std::path::Path::new(entry)].clone());
            let options = Options { importers: &[&vite], ..options };
            f(Project { tree, entry, options, importer: Some(&vite) })
        })
    }

    /// Starts another compile with files that changed since the start. Returns
    /// what the engine has to know about them. The importer is as good as new.
    fn start(&self, edits: Edits) -> Edits {
        let Some(vite) = self.importer else { return edits };
        let (told, others) = edits.into_iter().partition(|edit| edit.0 == self.entry);
        vite.start(others);
        told
    }

    /// What the importer was asked, and for how many milliseconds it ran.
    fn asked(&self) -> (Vec<String>, f64) {
        self.importer.map_or_else(Default::default, |vite| vite.asked())
    }

    /// A whole compile after some edits.
    fn compile(&self, edits: Edits) -> Result<Output, Failure> {
        let mut tree = self.tree.clone();
        edits::apply(&mut tree, self.start(edits));
        new_engine::compile(&tree, self.entry, &self.options)
    }

    fn watch(&self, next: &mut dyn FnMut(Result<Output, Failure>, Work) -> Option<Edits>) {
        self.start(Edits::new());
        new_engine::watch(&self.tree, self.entry, &self.options, &mut |result, work| {
            next(result, work).map(|edits| self.start(edits))
        });
    }
}

/// Each project as it is, and those that a stylesheet loads with `@import`.
fn jobs(root: &std::path::Path, filter: &str) -> Vec<projects::Job> {
    let mut jobs = projects::jobs(root, filter);
    jobs.retain(|job| [", expanded", ", imported"].iter().any(|end| job.name.ends_with(end)));
    jobs
}

/// Or else what differs.
pub fn same(a: &Result<Output, Failure>, b: &Result<Output, Failure>) -> Result<(), &'static str> {
    match (a, b) {
        (Ok(a), Ok(b)) if a.css != b.css => Err("CSS"),
        (Ok(a), Ok(b)) if a.messages != b.messages => Err("messages"),
        (Ok(a), Ok(b)) if a.loaded != b.loaded => Err("files"),
        (Ok(a), Ok(b)) => {
            let map = |o: &Output| o.map.as_ref().map(|m| (m.sources.clone(), m.mappings.clone()));
            if map(a) == map(b) { Ok(()) } else { Err("map") }
        }
        (Err(a), Err(b)) if (&a.error, &a.messages) == (&b.error, &b.messages) => Ok(()),
        _ => Err("result"),
    }
}

fn median(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// Prints what a session keeps after the first compile, and what each edit
/// adds. Only right for the first project of a process.
fn memory(project: &Project, edit: &Edit, rounds: usize) {
    let before = usage().ri_phys_footprint;
    let (mut round, mut first) = (0, 0);
    project.watch(&mut |result, _| {
        drop(result);
        let now = usage().ri_phys_footprint;
        if round == 0 {
            first = now;
        }
        if round == rounds {
            let kib = |bytes: u64| bytes as f64 / 1024.0;
            println!(
                "keeps {:.1} MiB, and {:.0} KiB more for each edit",
                kib(first - before) / 1024.0,
                kib(now.saturating_sub(first)) / rounds as f64
            );
            return None;
        }
        round += 1;
        Some(edit.files(round % 2 == 0))
    });
}

/// Prints how long a whole compile of a project takes and the first one of a
/// session. Then a line for each edit: a compile after it, one after it was
/// taken back, and for both how many of the statements ran.
/// With `pause` each of these comes after half a second in which nothing runs.
/// The time of an importer does not count.
pub fn time(root: &std::path::Path, filter: &str, mode: Mode, importer: bool, rounds: usize, pause: bool) {
    let wait = || {
        if pause {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    };
    for job in jobs(root, filter) {
        let mut input = Input { mode, ..Input::default() };
        job.load(&mut input);
        let edits = edits::of(&job);
        Project::with(&input, importer, |project| {
            let since = |start: Instant| start.elapsed().as_secs_f64() * 1e3 - project.asked().1;
            print!("{}: ", job.name.split(',').next().unwrap());
            memory(&project, &edits[0], rounds);
            let (mut whole, mut first) = (Vec::new(), Vec::new());
            for _ in 0..rounds {
                wait();
                project.start(Edits::new());
                let start = Instant::now();
                std::hint::black_box(new_engine::compile(&project.tree, project.entry, &project.options).is_ok());
                whole.push(since(start));
                wait();
                let start = Instant::now();
                project.watch(&mut |_, _| {
                    first.push(since(start));
                    None
                });
            }
            println!("  whole {:.3} ms, first {:.3} ms", median(&mut whole), median(&mut first));
            for edit in &edits {
                let truth = [project.compile(Edits::new()), project.compile(edit.files(false))];
                if let (Err(e), true) = (&truth[1], edit.kind != "error") {
                    panic!("{}: {}", edit.kind, e.error.message);
                }
                let mut times = [Vec::new(), Vec::new()];
                let mut did = [Work::default(), Work::default()];
                let (mut wrong, mut round, mut start) = (None, 0, Instant::now());
                project.watch(&mut |result, work| {
                    let time = since(start);
                    if round > 0 {
                        times[round % 2].push(time);
                        did[round % 2] = work;
                    }
                    if let Err(what) = same(&result, &truth[round % 2]) {
                        wrong.get_or_insert(what);
                    }
                    round += 1;
                    let files = (round <= rounds * 2).then(|| edit.files(round % 2 == 0))?;
                    drop(result);
                    wait();
                    start = Instant::now();
                    Some(files)
                });
                let [mut back, mut again] = times;
                let how = |work: &Work| match work.whole {
                    Some(why) => format!("whole: {why}"),
                    None => format!("{} of {}", work.ran, work.statements),
                };
                println!(
                    "  {:<6} {:7.3} ms ({}), back {:7.3} ms ({}){}",
                    edit.kind,
                    median(&mut again),
                    how(&did[1]),
                    median(&mut back),
                    how(&did[0]),
                    wrong.map_or(String::new(), |what| format!(", OTHER {what}"))
                );
            }
        });
    }
}

/// Makes this many edits in one session, all of gates/edits.txt in turn or
/// those of a kind. Prints a few times what one took and what the session keeps.
pub fn long(root: &std::path::Path, filter: &str, kind: &str, mode: Mode, rounds: usize) {
    for job in jobs(root, filter) {
        let mut input = Input { mode, ..Input::default() };
        job.load(&mut input);
        let mut edits = edits::of(&job);
        edits.retain(|edit| edit.kind != "error" && edit.kind.contains(kind));
        println!("{}", job.name.split(',').next().unwrap());
        input.with_options(|tree, entry, options| {
            let empty = usage().ri_phys_footprint;
            let (mut times, mut whole, mut round, mut start) = (Vec::new(), 0, 0, Instant::now());
            new_engine::watch(tree, entry, options, &mut |result, work| {
                times.push(start.elapsed().as_secs_f64() * 1e3);
                whole += usize::from(work.whole.is_some());
                drop(result);
                // Each edit has to be there as often as the others.
                if round == 0 || times.len() >= rounds / 10 && times.len() % (2 * edits.len()) == 0 {
                    let keeps = (usage().ri_phys_footprint - empty) as f64 / f64::from(1 << 20);
                    println!("  {round:5}: {:.3} ms, keeps {keeps:.1} MiB, {whole} whole", median(&mut times));
                    times.clear();
                }
                let files = (round < rounds).then(|| edits[round / 2 % edits.len()].files(round % 2 == 1))?;
                round += 1;
                start = Instant::now();
                Some(files)
            });
        });
    }
}

/// How many sessions share the files of a project.
const SESSIONS: usize = 24;

/// Makes edits in every file of the projects, in a few long sessions, and says
/// which did not give what a whole compile gives.
pub fn everywhere(root: &std::path::Path, filter: &str, mode: Mode, importer: bool) -> bool {
    let jobs = jobs(root, filter);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(vec![Vec::new(); jobs.len()]);
    let work = || loop {
        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(job) = jobs.get(i % jobs.len()).filter(|_| i < SESSIONS * jobs.len()) else { return };
        let mut input = Input { mode, ..Input::default() };
        job.load(&mut input);
        let found = Project::with(&input, importer, |project| check(&input, &project, i / jobs.len()));
        done.lock().unwrap()[i % jobs.len()].push(found);
    };
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work).unwrap();
        }
    });
    let mut good = true;
    for (job, sessions) in jobs.iter().zip(done.into_inner().unwrap()) {
        let mut all = Found::default();
        for found in sessions {
            (all.edits, all.rebuilt, all.ran) =
                (all.edits + found.edits, all.rebuilt + found.rebuilt, all.ran + found.ran);
            found.whole.into_iter().for_each(|(why, count)| *all.whole.entry(why).or_default() += count);
            all.wrong += &found.wrong;
        }
        let ran = all.ran as f64 / all.rebuilt.max(1) as f64;
        let name = job.name.split(',').next().unwrap();
        println!("{name}: {} edits and back, {} rebuilt, {ran:.1} statements ran each", all.edits, all.rebuilt);
        all.whole.iter().for_each(|(why, count)| println!("  {count} whole: {why}"));
        print!("{}", all.wrong);
        good &= all.wrong.is_empty();
    }
    good
}

#[derive(Default, Clone)]
struct Found {
    edits: usize,
    rebuilt: usize,
    ran: usize,
    whole: std::collections::BTreeMap<&'static str, usize>,
    wrong: String,
}

/// Makes the edits of one session, and takes each back.
fn check(input: &Input, project: &Project, session: usize) -> Found {
    // An importer that loads all files but the entry is asked for those that count.
    let loads = Project::with(input, true, |project| (project.compile(Edits::new()), project.asked().0).1);
    let loads: HashSet<&str> = loads.iter().filter_map(|asked| asked.strip_prefix("load file://")).collect();
    let is_used = |path: &str| path == project.entry || loads.contains(path);
    let mut files: Vec<_> = input.grass.files.iter().map(|(path, text)| (path.to_str().unwrap(), &text[..])).collect();
    files.sort();
    let mine = files.into_iter().skip(session).step_by(SESSIONS);
    let used = mine.filter(|(path, _)| is_used(path));
    let edits = edits::everywhere(used);
    let whole = |edits: Edits| (project.compile(edits), project.asked().0);
    let original = whole(Edits::new());
    let mut found = Found { edits: edits.len(), ..Found::default() };
    if session == 0 && same(&original.0, &input.with_options(new_engine::compile)).is_err() {
        found.wrong += "  the importer gives something else\n";
    }
    // Even ones have the files as they are, odd ones an edit.
    let mut number = 0;
    project.watch(&mut |result, work| {
        let asked = project.asked().0;
        let edit = edits.get(number / 2);
        let truth = edit.filter(|_| number % 2 == 1).map(|e| whole(e.files(false)));
        let truth = truth.as_ref().unwrap_or(&original);
        let as_asked = if asked == truth.1 { Ok(()) } else { Err("questions") };
        if let Err(what) = same(&result, &truth.0).and(as_asked) {
            let last = &edits[number.max(1).div_ceil(2) - 1];
            found.wrong += &format!("  OTHER {what}: {} in {}, {}\n", last.kind, last.changes[0].path, number % 2);
        }
        match work.whole {
            Some("the first compile") => {}
            Some(why) => *found.whole.entry(why).or_default() += 1,
            None => (found.ran, found.rebuilt) = (found.ran + work.ran, found.rebuilt + 1),
        }
        number += 1;
        Some(edit?.files(number % 2 == 0))
    });
    found
}

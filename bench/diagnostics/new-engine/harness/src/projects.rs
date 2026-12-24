//! Compares the engine with what Dart Sass gave for the fifteen projects, as
//! gates/expected.mjs stored it in --root, or counts its instructions. --entry
//! picks some by name.

use std::{
    collections::BTreeMap,
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::{Input, Mode, usage};

/// A directory that gates/expected.mjs wrote.
pub struct Job {
    directory: PathBuf,
    pub name: String,
    pub root: PathBuf,
    pub entry: PathBuf,
    load: PathBuf,
    compressed: bool,
}

impl Job {
    pub fn read(directory: PathBuf) -> Job {
        let text = std::fs::read_to_string(directory.join("job")).unwrap();
        let [name, root, entry, load, style] = text.split('\n').collect::<Vec<_>>()[..] else { panic!("{text}") };
        let root = PathBuf::from(root);
        Job {
            name: name.to_owned(),
            entry: root.join(entry),
            load: crate::normalize(&root.join(load)),
            root,
            directory,
            compressed: style == "compressed",
        }
    }

    pub fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.directory.join(name)).unwrap()
    }

    /// Makes this the entry of `input`. The files next to it are not there yet.
    fn enter(&self, input: &mut Input) {
        input.entry = self.entry.to_str().unwrap().to_owned();
        input.load_paths = vec![self.load.to_str().unwrap().to_owned()];
        input.directory = self.root.to_str().unwrap().to_owned();
        input.compressed |= self.compressed;
        input.add(&self.entry, self.file("text").into_bytes());
    }

    pub fn load(&self, input: &mut Input) {
        input.load(&self.root);
        self.enter(input);
    }

    /// What is not as Dart Sass has it.
    fn judge(&self, tree: &new_engine::FileTree) -> Option<String> {
        let mut input = Input { mode: Mode::Map, new: tree.clone(), ..Input::default() };
        self.enter(&mut input);
        let some = input.answer();
        input.mode = Mode::Verbose;
        let all = input.answer();
        let css = match some.css {
            Ok(css) => css,
            Err(e) => return Some(e),
        };
        let join = |messages: Vec<String>| messages.iter().flat_map(|m| [m, "\n"]).collect::<String>();
        [
            ("CSS", css, "css"),
            ("map", some.map, "map"),
            ("messages", join(some.messages), "some"),
            ("all messages", join(all.messages), "all"),
        ]
        .into_iter()
        .find_map(|(what, ours, file)| {
            let theirs = self.file(file);
            if ours == theirs {
                return None;
            }
            let (ours, theirs) = if file == "map" { (mappings(&ours), mappings(&theirs)) } else { (ours, theirs) };
            (ours != theirs).then(|| format!("other {what}: {}", crate::first_difference(&theirs, &ours)))
        })
    }
}

/// Each mapping of a map as `css` line and column, and file, line and column.
/// Files that no mapping uses don't matter.
pub fn mappings(map: &str) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut files: Vec<&str> = map.split('\n').collect();
    let (mut last, mut out) = ([0i64; 4], String::new());
    for (i, line) in files.pop().unwrap().split(';').enumerate() {
        last[0] = 0;
        for mapping in line.split(',').filter(|m| !m.is_empty()) {
            let (mut value, mut shift, mut field) = (0, 0, 0);
            for c in mapping.bytes() {
                let digit = DIGITS.iter().position(|&d| d == c).unwrap() as i64;
                value += (digit & 31) << shift;
                shift += 5;
                if digit & 32 == 0 {
                    last[field] += if value & 1 == 1 { -(value >> 1) } else { value >> 1 };
                    (value, shift, field) = (0, 0, field + 1);
                }
            }
            let [column, file, line, at] = last;
            out += &format!("{}:{} > {} {}:{}\n", i + 1, column + 1, files[file as usize], line + 1, at + 1);
        }
    }
    out
}

pub fn jobs(root: &Path, filter: &str) -> Vec<Job> {
    let mut jobs: Vec<Job> = std::fs::read_dir(root).unwrap().map(|d| Job::read(d.unwrap().path())).collect();
    jobs.retain(|job| job.name.contains(filter));
    jobs.sort_by(|a, b| a.name.cmp(&b.name));
    jobs
}

/// Each project as it is.
pub fn inputs(root: &Path) -> Vec<Input> {
    let load = |job: &Job| {
        let mut input = Input::default();
        job.load(&mut input);
        input
    };
    jobs(root, ", expanded").iter().map(load).collect()
}

/// Prints how many million instructions each project takes, with warnings and
/// with a source map too.
pub fn cost(root: &Path, filter: &str) {
    for job in jobs(root, ", expanded").iter().filter(|job| job.name.contains(filter)) {
        let mut input = Input::default();
        job.load(&mut input);
        let counts = [Mode::Messages, Mode::Map].map(|mode| {
            input.mode = mode;
            let count = || {
                let before = usage().ri_instructions;
                std::hint::black_box(input.compile("new").unwrap());
                usage().ri_instructions - before
            };
            let mut counts: Vec<u64> = (0..12).map(|_| count()).collect();
            counts.sort_unstable();
            counts[3] as f64 / 1e6
        });
        println!("{} {:.3} {:.3}", job.name.trim_end_matches(", expanded"), counts[0], counts[1]);
    }
}

/// Returns whether all are the same. With `first` it ends at one that is not.
pub fn run(root: &Path, filter: &str, first: bool) -> bool {
    let jobs = jobs(root, filter);
    let mut trees = BTreeMap::new();
    for job in &jobs {
        trees.entry(&job.root).or_insert_with(|| {
            let mut input = Input::default();
            input.load(&job.root);
            input.new
        });
    }
    let (next, wrong) = (Mutex::new(jobs.iter()), Mutex::new(Vec::new()));
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let work = || loop {
                let Some(job) = next.lock().unwrap().next() else { break };
                let said = std::panic::catch_unwind(AssertUnwindSafe(|| job.judge(&trees[&job.root])));
                if let Some(said) = said.unwrap_or_else(|_| Some("panic".to_owned())) {
                    if first {
                        std::process::exit(1);
                    }
                    wrong.lock().unwrap().push(format!("[{}] {said}", job.name));
                }
            };
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work).unwrap();
        }
    });
    let wrong = wrong.into_inner().unwrap();
    wrong.iter().for_each(|w| println!("{w}"));
    println!("{}/{} ways to compile the projects are the same", jobs.len() - wrong.len(), jobs.len());
    wrong.is_empty() && !jobs.is_empty()
}

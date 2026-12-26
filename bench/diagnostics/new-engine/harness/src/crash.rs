//! Looks for crashes and hangs, and never at the CSS: it cuts off the
//! stylesheets of sass-spec and of the projects, puts an odd character into
//! them or takes some out, and compiles them for some seconds.

use std::{
    collections::BTreeMap,
    panic::AssertUnwindSafe,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use crate::{Input, Mode, projects, spec::cases::Cases};

const ODD: [&str; 23] = [
    "é", "🎉", "\u{301}", "\u{a0}", "\0", "\r", "\u{2028}", "\\", "\\e9 ", "#{", "}", "(", ")", "\"", "/*", "&", "@",
    "%", "!", "1e999", "-", "[", ">",
];

const WORKERS: usize = 8;

thread_local! {
    /// Where the last crash of a thread was.
    static PLACE: std::cell::Cell<String> = const { std::cell::Cell::new(String::new()) };
}

/// Keeps crashes from being printed, for `caught`.
pub fn note_places() {
    std::panic::set_hook(Box::new(|panic| {
        PLACE.set(panic.location().map(|at| format!("{}:{}", at.file(), at.line())).unwrap_or_default());
    }));
}

/// Runs `f`. If that crashes, says where, and after ": " how.
pub fn caught<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(f)).map_err(|panic| {
        let said = panic.downcast_ref::<String>().cloned();
        let said = said.or(panic.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default();
        format!("crash at {}: {said}", PLACE.take())
    })
}

/// Random numbers that are the same for the same seed (SplitMix64).
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

/// `root` is target, with sass-spec and what gates/expected.mjs wrote.
pub fn run(root: &Path, seconds: usize, seed: u64) -> bool {
    // sass-spec first, with a list of its cases, then the projects. For a case
    // only the entry gets damaged, for a project any file.
    let mut spec = Input::default();
    let cases = Cases::collect(&root.join("sass-spec/spec").canonicalize().unwrap(), &mut spec);
    let entries: Vec<_> = cases.all.into_iter().map(|c| c.path).collect();
    let mut inputs = vec![(spec, entries)];
    for input in projects::inputs(&root.join("expected")) {
        let mut files: Vec<_> = input.grass.files.keys().cloned().collect();
        files.sort();
        inputs.push((input, files));
    }
    let end = Instant::now() + Duration::from_secs(seconds as u64);
    let found = Mutex::new(BTreeMap::<String, (usize, String)>::new());
    let current = Mutex::new(vec![None::<(Instant, String)>; WORKERS]);
    let (count, left) = (AtomicUsize::new(0), AtomicUsize::new(WORKERS));
    note_places();
    std::thread::scope(|scope| {
        for worker in 0..WORKERS {
            let (inputs, found, current, count, left) = (&inputs, &found, &current, &count, &left);
            let work = move || {
                let mut trees: Vec<_> = inputs.iter().map(|(input, _)| input.new.clone()).collect();
                let mut random = Random(seed.wrapping_mul(1000).wrapping_add(worker as u64 + 1));
                while Instant::now() < end {
                    // A project takes as long as hundreds of cases.
                    let which = if random.below(100) == 0 { 1 + random.below(inputs.len() - 1) } else { 0 };
                    let (from, files) = &inputs[which];
                    let path = &files[random.below(files.len())];
                    let name = path.to_str().unwrap();
                    let text = damage(&from.grass.files[path], &mut random);
                    if text.windows(6).any(|w| w == b"@while") {
                        // Damage can make it endless, in Dart Sass too.
                        continue;
                    }
                    current.lock().unwrap()[worker] =
                        Some((Instant::now(), String::from_utf8_lossy(&text).into_owned()));
                    trees[which].insert(name.to_owned(), text);
                    let mut input = Input {
                        mode: [Mode::Map, Mode::Verbose][random.below(2)],
                        new: std::mem::take(&mut trees[which]),
                        entry: if which == 0 { name.to_owned() } else { from.entry.clone() },
                        load_paths: from.load_paths.clone(),
                        compressed: random.below(2) == 0,
                        ..Input::default()
                    };
                    let result = caught(|| input.answer());
                    input.new.insert(name.to_owned(), from.grass.files[path].clone());
                    trees[which] = input.new;
                    let (_, text) = current.lock().unwrap()[worker].take().unwrap();
                    count.fetch_add(1, Relaxed);
                    if let Err(said) = result {
                        note(found, said, text);
                    }
                }
                left.fetch_sub(1, Relaxed);
            };
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work).unwrap();
        }
        while left.load(Relaxed) > 0 {
            std::thread::sleep(Duration::from_millis(20));
            let most = if crate::takes_too_much() { 0 } else { 10_000 };
            // Of those that run now the first is the one that fills the memory.
            let first = current.lock().unwrap().iter().flatten().min_by_key(|c| c.0).cloned();
            let slow = first.filter(|c| c.0.elapsed().as_millis() > most);
            if let Some((_, text)) = slow {
                note(&found, "hangs".to_owned(), text);
                report(&found, &count);
                std::process::exit(1);
            }
        }
    });
    report(&found, &count)
}

type Found = Mutex<BTreeMap<String, (usize, String)>>;

/// Keeps the shortest stylesheet for each kind of crash.
fn note(found: &Found, said: String, text: String) {
    let (place, said) = said.split_once(": ").unwrap_or((&said, ""));
    let what = said.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).take(110);
    let kind = format!("{place}: {}", what.collect::<String>());
    let mut found = found.lock().unwrap();
    let (n, shortest) = found.entry(kind).or_insert((0, text.clone()));
    *n += 1;
    if text.len() < shortest.len() {
        *shortest = text;
    }
}

fn report(found: &Found, count: &AtomicUsize) -> bool {
    let found = found.lock().unwrap();
    for (kind, (n, text)) in found.iter() {
        println!("{n} times, {kind}\n  {:?}", text.chars().take(600).collect::<String>());
    }
    println!("{} damaged stylesheets, {} kinds of crashes and hangs", count.load(Relaxed), found.len());
    found.is_empty()
}

fn damage(bytes: &[u8], random: &mut Random) -> Vec<u8> {
    let mut text: Vec<char> = String::from_utf8_lossy(bytes).chars().collect();
    let at = random.below(text.len() + 1);
    match random.below(3) {
        0 => text.truncate(at),
        1 => drop(text.splice(at..at, ODD[random.below(ODD.len())].chars())),
        _ => drop(text.drain(at..(at + 1 + random.below(4)).min(text.len()))),
    }
    text.into_iter().collect::<String>().into_bytes()
}

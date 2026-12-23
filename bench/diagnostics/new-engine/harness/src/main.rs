//! Compares the new engine with Grass in one process: same allocator, files
//! preloaded in memory, one fresh compile per call.
//!
//! compare <mode> --root DIR --entry FILE [--entry-text FILE] [--append FILE] [options]
//!
//! Modes:
//!   time   alternate the engines; report median, p95 and instructions
//!   check  compile once with each and compare bytes
//!   css    print one engine's CSS (--a), and its messages to stderr
//!   map    print the source map of one engine (--a): the files, then the
//!          mappings
//!   peak   peak memory of one compile in a fresh process (--a)
//!   loop   compile repeatedly with one engine, for a profiler (--a)
//!   spec   compare on every case of a sass-spec directory (--root); --entry
//!          filters by path, and --a all, names or update does what it does in
//!          gates/spec.sh. Build with `--profile spec`, which can catch panics.
//!   serve  compile what the fuzzers send, see serve.rs
//!
//! `--host yes` adds the functions and importers of host.rs to the engine, and
//! `--compressed yes` compresses the CSS.
//!
//! `--mode` picks what a compile gives:
//!   quiet     only the CSS, the default
//!   messages  also every warning and `@debug`, with its text and place. The
//!             engine leaves out repeated deprecations as Dart Sass does
//!   map       the same as messages, and a source map
//!   verbose   the same as messages with all deprecations
//!   all       everything

mod host;
mod serve;
mod spec;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io,
    path::{Component, Path, PathBuf},
    time::Instant,
};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Debug, Default)]
struct MemFs {
    files: HashMap<PathBuf, Vec<u8>>,
    dirs: HashSet<PathBuf>,
}

impl grass_compiler::Fs for MemFs {
    fn is_dir(&self, path: &Path) -> bool {
        self.dirs.contains(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

/// What macOS has counted for this process so far.
fn usage() -> libc::rusage_info_v4 {
    // SAFETY: the struct is plain data that the call fills in.
    unsafe {
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let out = (&mut info as *mut libc::rusage_info_v4).cast();
        assert_eq!(libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, out), 0, "no counters");
        info
    }
}

fn counters() -> (u64, u64) {
    let info = usage();
    (info.ri_instructions, info.ri_cycles)
}

fn peak_footprint() -> u64 {
    usage().ri_lifetime_max_phys_footprint
}

/// What a compile gives besides the CSS.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Quiet,
    Messages,
    Map,
    Verbose,
    All,
}

impl Mode {
    fn maps(self) -> bool {
        matches!(self, Mode::Map | Mode::All)
    }
}

/// What a compile gave.
struct Answer {
    /// The CSS or the text of the error.
    css: Result<String, String>,
    messages: Vec<String>,
    /// Writes down the map: the files, one per line, and then the mappings.
    map: Option<Box<dyn Fn() -> String>>,
}

/// Keeps what Grass has to say.
#[derive(Debug, Default)]
struct Collector(RefCell<Vec<(grass_compiler::codemap::SpanLoc, String)>>);

impl Collector {
    fn add(&self, location: grass_compiler::codemap::SpanLoc, message: &str) {
        self.0.borrow_mut().push((location, message.to_owned()));
    }
}

impl grass_compiler::Logger for Collector {
    fn debug(&self, location: grass_compiler::codemap::SpanLoc, message: &str) {
        self.add(location, message);
    }
    fn warn(&self, location: grass_compiler::codemap::SpanLoc, message: &str) {
        self.add(location, message);
    }
}

struct Input {
    mode: Mode,
    grass: MemFs,
    new: new_engine::FileTree,
    entry: String,
    load_paths: Vec<String>,
    /// Messages show paths from here, or from the entry if it is empty.
    directory: String,
    /// Whether the engine gets the functions and importers of host.rs.
    host: bool,
    compressed: bool,
}

impl Input {
    fn compile(&self, engine: &str) -> Result<String, String> {
        self.answer(engine).css
    }

    fn answer(&self, engine: &str) -> Answer {
        self.compile_entry(engine, &self.entry, &self.load_paths)
    }

    fn compile_entry(&self, engine: &str, entry: &str, load_paths: &[String]) -> Answer {
        match engine {
            "grass" => {
                let mut options = grass_compiler::Options::default().fs(&self.grass);
                let logger = Collector::default();
                options = if self.mode == Mode::Quiet { options.quiet(true) } else { options.logger(&logger) };
                for path in load_paths {
                    options = options.load_path(path);
                }
                let options = options.source_map(self.mode.maps());
                let options = if self.compressed { options.style(grass_compiler::OutputStyle::Compressed) } else { options };
                let (css, map) = match grass_compiler::from_path_with_source_map(entry, &options) {
                    Ok((css, map)) => (Ok(css), map),
                    Err(e) => (Err(e.to_string()), None),
                };
                // Grass worked out the places. Putting them in the text is not
                // part of what it does.
                let messages = logger.0.into_inner().into_iter().map(|(_, text)| text).collect();
                // Its mappings are only in a JSON text.
                let map = map.map(|map| Box::new(move || map.to_json(None, false)) as Box<dyn Fn() -> String>);
                Answer { css, messages, map }
            }
            "new" => {
                let mut directory = self.directory.clone();
                if directory.is_empty() {
                    directory = Path::new(entry).parent().unwrap().to_str().unwrap().to_owned();
                }
                let style = new_engine::Style { ascii: true, directory };
                let messages = match self.mode {
                    Mode::Quiet => new_engine::Messages::None,
                    Mode::Messages | Mode::Map => new_engine::Messages::Some,
                    Mode::Verbose | Mode::All => new_engine::Messages::All,
                };
                let host = host::TestHost::new(&self.grass.files, Path::new(entry).parent().unwrap());
                let (functions, importers) = if self.host { (host.functions(), host.importers()) } else { Default::default() };
                let options = new_engine::Options {
                    load_paths,
                    style,
                    messages,
                    source_map: self.mode.maps(),
                    compressed: self.compressed,
                    functions: &functions,
                    importers: &importers,
                };
                match new_engine::compile(&self.new, entry, &options) {
                    Ok(output) => {
                        let map = output.map.map(|map| {
                            let write = move || map.sources.iter().chain([&map.mappings]).cloned().collect::<Vec<_>>().join("\n");
                            Box::new(write) as Box<dyn Fn() -> String>
                        });
                        Answer { css: Ok(output.css), messages: output.messages, map }
                    }
                    Err(e) => {
                        let refused = if e.unsupported { "unsupported: " } else { "" };
                        Answer { css: Err(format!("{refused}{}", e.text)), messages: e.messages, map: None }
                    }
                }
            }
            _ => panic!("unknown engine {engine}"),
        }
    }
}

fn parse_mode(name: &str) -> Mode {
    match name {
        "quiet" => Mode::Quiet,
        "messages" => Mode::Messages,
        "map" => Mode::Map,
        "all" => Mode::All,
        "verbose" => Mode::Verbose,
        _ => panic!("unknown mode {name}"),
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

fn load(root: &Path, input: &mut Input) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        input.grass.dirs.insert(dir.clone());
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != ".git" && name != "docs" && name != "site" && name != "dist" {
                    stack.push(path);
                }
            } else if path.to_str().unwrap().contains("/host:") || [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e)) {
                add(input, &path, std::fs::read(&path).unwrap());
            }
        }
    }
}

fn add(input: &mut Input, path: &Path, bytes: Vec<u8>) {
    input
        .new
        .insert(path.to_str().unwrap().to_owned(), bytes.clone());
    input.grass.files.insert(path.to_path_buf(), bytes);
}

fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn first_difference(a: &str, b: &str) -> String {
    let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    let at = (0..la.len().max(lb.len()))
        .find(|&i| la.get(i) != lb.get(i))
        .unwrap_or(la.len());
    let show = |l: &[&str]| l[at.saturating_sub(4).min(l.len())..(at + 4).min(l.len())].join("\n");
    format!("line {}\n--- a\n{}\n--- b\n{}", at + 1, show(&la), show(&lb))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().expect("mode");
    if mode == "serve" {
        return serve::run();
    }
    let (mut a, mut b) = ("grass".to_owned(), "new".to_owned());
    let (mut rounds, mut warmups) = (60usize, 6usize);
    let (mut root, mut entry, mut entry_text, mut append) = (None, None, None, Vec::new());
    let mut replace: Vec<(String, String)> = Vec::new();
    let mut load_paths = Vec::new();
    let mut mode_of_compile = Mode::Quiet;
    let (mut host, mut compressed) = (false, false);
    while let Some(flag) = args.next() {
        let value = args.next().expect("value");
        match flag.as_str() {
            "--a" => a = value,
            "--b" => b = value,
            "--rounds" => rounds = value.parse().unwrap(),
            "--warmups" => warmups = value.parse().unwrap(),
            "--root" => root = Some(value),
            "--entry" => entry = Some(value),
            "--entry-text" => entry_text = Some(value),
            "--append" => append.push(value),
            "--mode" => mode_of_compile = parse_mode(&value),
            "--host" => host = value == "yes",
            "--compressed" => compressed = value == "yes",
            "--load-path" => load_paths.push(value),
            // file=replacement file: compile with one file's content changed
            "--replace" => {
                let (file, with) = value.split_once('=').expect("file=with");
                replace.push((file.to_owned(), with.to_owned()));
            }
            _ => panic!("unknown flag {flag}"),
        }
    }
    let root = normalize(&std::fs::canonicalize(root.expect("--root")).unwrap());
    let entry = root.join(entry.expect("--entry"));
    let mut input = Input {
        mode: mode_of_compile,
        grass: MemFs::default(),
        new: new_engine::FileTree::default(),
        entry: entry.to_str().unwrap().to_owned(),
        load_paths: load_paths
            .iter()
            .map(|p| root.join(p).to_str().unwrap().to_owned())
            .collect(),
        directory: root.to_str().unwrap().to_owned(),
        host,
        compressed,
    };
    if mode == "spec" {
        input.directory.clear();
        let filter = entry.strip_prefix(&root).unwrap().to_str().unwrap().to_owned();
        std::process::exit(i32::from(!spec::run(&root, input, &filter, &a)));
    }
    load(&root, &mut input);
    for (file, with) in replace {
        add(&mut input, &root.join(file), std::fs::read(with).unwrap());
    }
    if entry_text.is_some() || !append.is_empty() {
        let mut text = std::fs::read(entry_text.as_deref().map_or(entry.as_path(), Path::new)).unwrap();
        for file in append {
            text.push(b'\n');
            text.extend(std::fs::read(file).unwrap());
        }
        add(&mut input, &entry, text);
    }

    match mode.as_str() {
        "css" => {
            let answer = input.answer(&a);
            answer.messages.iter().for_each(|m| eprintln!("{m}"));
            match answer.css {
                Ok(css) => print!("{css}"),
                Err(e) => {
                    eprintln!("{a}: {e}");
                    std::process::exit(1);
                }
            }
        }
        "map" => {
            input.mode = Mode::Map;
            let map = input.answer(&a).map.expect("a map");
            println!("{}", map());
        }
        "check" => {
            let (ra, rb) = (input.compile(&a), input.compile(&b));
            match (ra, rb) {
                (Ok(x), Ok(y)) if x == y => {
                    println!("same {} bytes, hash {:016x}", x.len(), hash(&x));
                }
                (Ok(x), Ok(y)) => {
                    println!("DIFFERENT {} vs {} bytes, {}", x.len(), y.len(), first_difference(&x, &y));
                    std::process::exit(1);
                }
                (Err(x), Err(y)) => {
                    println!("both fail\n{a}: {}\n{b}: {}", x.lines().next().unwrap_or(""), y);
                    std::process::exit(3);
                }
                (x, y) => {
                    println!("one fails\n{a}: {:?}\n{b}: {:?}", x.map(|s| s.len()), y.map(|s| s.len()));
                    std::process::exit(2);
                }
            }
        }
        "peak" => {
            let before = peak_footprint();
            let css = input.compile(&a).unwrap();
            println!("{a}: peak footprint grew {:.2} MiB (css {} bytes)",
                (peak_footprint() - before) as f64 / 1048576.0, css.len());
        }
        "loop" => {
            let start = Instant::now();
            let mut n = 0;
            while start.elapsed().as_secs_f64() < rounds as f64 {
                std::hint::black_box(input.compile(&a).unwrap());
                n += 1;
            }
            println!("{n} compiles, {:.3} ms each", start.elapsed().as_secs_f64() * 1e3 / n as f64);
        }
        "time" => {
            let engines = [&a, &b];
            let mut times = [Vec::new(), Vec::new()];
            let mut instr = [Vec::new(), Vec::new()];
            let mut hashes = [0, 0];
            for round in 0..warmups + rounds {
                for step in 0..2 {
                    let i = (round + step) % 2;
                    let c0 = counters();
                    let t = Instant::now();
                    let css = std::hint::black_box(input.compile(engines[i]));
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    let c1 = counters();
                    let css = css.unwrap_or_else(|e| panic!("{}: {e}", engines[i]));
                    hashes[i] = hash(&css);
                    if round >= warmups {
                        times[i].push(ms);
                        instr[i].push((c1.0 - c0.0) as f64 / 1e6);
                    }
                }
            }
            let mut med = [[0.0; 2]; 2];
            for i in 0..2 {
                times[i].sort_by(f64::total_cmp);
                instr[i].sort_by(f64::total_cmp);
                med[i] = [times[i][rounds / 2], instr[i][rounds / 2]];
                println!(
                    "{:<6} median {:8.3} ms  p95 {:8.3} ms  min {:8.3} ms  {:9.3} M instructions  css {:016x}",
                    engines[i], med[i][0], times[i][rounds * 95 / 100], times[i][0], med[i][1], hashes[i]
                );
            }
            println!(
                "{} is {:.2}x faster than {} ({:.2}x fewer instructions); output {}",
                b, med[0][0] / med[1][0], a, med[0][1] / med[1][1],
                if hashes[0] == hashes[1] { "same" } else { "DIFFERENT" }
            );
        }
        _ => panic!("unknown mode {mode}"),
    }
}

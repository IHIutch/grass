//! Compares the new engine with Grass in one process: same allocator, files
//! preloaded in memory, one fresh compile per call.
//!
//! compare <mode> --root DIR --entry FILE [--entry-text FILE] [--append FILE] [options]
//!
//! Modes:
//!   time   alternate the engines; report median, p95 and instructions
//!   check  compile once with each and compare bytes
//!   css    print one engine's CSS (--a)
//!   peak   peak memory of one compile in a fresh process (--a)
//!   loop   compile repeatedly with one engine, for a profiler (--a)
//!   spec   compare on every case of a sass-spec directory (--root); --entry
//!          filters by path, and --a all, names or update does what it does in
//!          gates/spec.sh. Build with `--profile spec`, which can catch panics.
//!   serve  compile what the fuzzers send, see serve.rs

mod serve;
mod spec;

use std::{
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

struct Input {
    grass: MemFs,
    new: new_engine::FileTree,
    entry: String,
    load_paths: Vec<String>,
}

impl Input {
    fn compile(&self, engine: &str) -> Result<String, String> {
        self.compile_entry(engine, &self.entry, &self.load_paths)
    }

    fn compile_entry(&self, engine: &str, entry: &str, load_paths: &[String]) -> Result<String, String> {
        match engine {
            "grass" => {
                let mut options = grass_compiler::Options::default().fs(&self.grass).quiet(true);
                for path in load_paths {
                    options = options.load_path(path);
                }
                grass_compiler::from_path(entry, &options).map_err(|e| e.to_string())
            }
            "new" => {
                let directory = Path::new(entry).parent().unwrap().to_str().unwrap().to_owned();
                let style = new_engine::Style { ascii: true, directory };
                let options = new_engine::Options { load_paths, style };
                new_engine::compile(&self.new, entry, &options).map_err(|e| {
                    let refused = if e.unsupported { "unsupported: " } else { "" };
                    format!("{refused}{}", e.text)
                })
            }
            _ => panic!("unknown engine {engine}"),
        }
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
            } else if [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e)) {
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
        grass: MemFs::default(),
        new: new_engine::FileTree::default(),
        entry: entry.to_str().unwrap().to_owned(),
        load_paths: load_paths
            .iter()
            .map(|p| root.join(p).to_str().unwrap().to_owned())
            .collect(),
    };
    if mode == "spec" {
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
        "css" => match input.compile(&a) {
            Ok(css) => print!("{css}"),
            Err(e) => {
                eprintln!("{a}: {e}");
                std::process::exit(1);
            }
        },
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

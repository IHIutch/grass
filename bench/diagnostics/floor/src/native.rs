//! Runs Grass inside one process, the way a warm build tool would, and reports
//! how long a compile takes. Linked against an instrumented Grass, the same
//! program collects the traces.
//!
//!     native time <runs> <entry> [load path]...   nanoseconds and instructions of each run
//!     native files <entry> [load path]...         every file the compile read
//!     native css <entry> [load path]...           the CSS

mod counters;

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    hint::black_box,
    path::Path,
    time::Instant,
};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn options(load_paths: &[String]) -> grass::Options<'static> {
    let options = grass::Options::default().quiet(true);
    load_paths.iter().fold(options, |o, p| o.load_path(p))
}

fn digest(css: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    css.hash(&mut hasher);
    hasher.finish()
}

fn compile(entry: &str, load_paths: &[String]) -> String {
    match grass::from_path(entry, &options(load_paths)) {
        Ok(css) => css,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&String> = args.iter().collect();
    match args.as_slice() {
        [mode, runs, entry, paths @ ..] if *mode == "time" => {
            let paths: Vec<String> = paths.iter().map(|p| (*p).clone()).collect();
            let runs: usize = runs.parse().expect("a number of runs");
            let expected = digest(&compile(entry, &paths));
            // Settle the allocator and branch predictors.
            for _ in 0..4 {
                black_box(compile(entry, &paths));
            }
            for _ in 0..runs {
                let before = counters::instructions();
                let start = Instant::now();
                let css = black_box(compile(entry, &paths));
                let elapsed = start.elapsed().as_nanos();
                let instructions = counters::instructions() - before;
                assert_eq!(digest(&css), expected, "the CSS changed between runs");
                println!("{elapsed},{instructions}");
            }
        }
        [mode, entry, paths @ ..] if *mode == "files" => {
            let paths: Vec<String> = paths.iter().map(|p| (*p).clone()).collect();
            let (_, files) = grass::from_path_with_loaded_files(
                entry,
                &options(&paths).dependency_tracking(true),
            )
            .unwrap_or_else(|error| panic!("{error}"));
            for file in files {
                println!("{}", Path::new(&file).display());
            }
        }
        [mode, entry, paths @ ..] if *mode == "css" => {
            let paths: Vec<String> = paths.iter().map(|p| (*p).clone()).collect();
            print!("{}", compile(entry, &paths));
        }
        _ => panic!("see the top of native.rs for how to run this"),
    }
}

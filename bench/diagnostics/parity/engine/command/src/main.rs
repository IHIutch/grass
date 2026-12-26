//! Compiles a file and prints the CSS, and reads each file when the engine asks
//! for it. Without arguments it does nothing, which times the start alone.
//! `--times` also prints how long the engine took, and the files in it.

use new_engine::host::{Context, Importer, Loaded, Syntax};
use new_engine::{compile, FileTree, Messages, Options, Style};
use std::cell::Cell;
use std::io::Write;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Disk {
    time: Cell<Duration>,
}

impl Disk {
    fn timed<T>(&self, run: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let done = run();
        self.time.set(self.time.get() + start.elapsed());
        done
    }
}

fn find(path: &str) -> Option<String> {
    let (dir, name) = path.split_at(path.rfind('/')? + 1);
    let ends: &[&str] = if name.ends_with(".scss") { &[""] } else { &[".sass", ".scss", ".css"] };
    let names = ends.iter().flat_map(|end| ["_", ""].map(|prefix| [dir, prefix, name, end].concat()));
    names.into_iter().find(|file| std::fs::metadata(file).is_ok_and(|m| m.is_file()))
}

impl Importer for Disk {
    fn canonicalize(&self, url: &str, _: &Context) -> Result<Option<String>, String> {
        let Some(path) = url.strip_prefix("file://") else { return Ok(None) };
        let found = self.timed(|| find(path).or_else(|| find(&format!("{path}/index"))));
        Ok(found.map(|path| format!("file://{path}")))
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        let text = self.timed(|| std::fs::read_to_string(&url[7..]));
        let syntax = if url.ends_with(".css") { Syntax::Css } else { Syntax::Scss };
        text.map(|text| Some(Loaded { text, syntax, source_map_url: Some(url.to_owned()) })).map_err(|e| e.to_string())
    }
}

fn main() {
    let start = Instant::now();
    let Some(entry) = std::env::args().nth(1) else { return };
    let entry = std::fs::canonicalize(entry).unwrap();
    let directory = std::env::current_dir().unwrap().to_str().unwrap().to_owned();
    let disk = Disk { time: Cell::default() };
    let options = Options {
        style: Style { directory, ..Style::default() },
        messages: Messages::Some,
        entry: Some(&disk),
        ..Options::default()
    };
    let url = format!("file://{}", entry.to_str().unwrap());
    match compile(&FileTree::default(), &url, &options) {
        Ok(output) => {
            output.messages.iter().for_each(|m| eprintln!("{}", m.text(&options.style)));
            std::io::stdout().write_all(output.css.as_bytes()).unwrap();
        }
        Err(e) => {
            eprintln!("{}", e.error.text(&options.style));
            std::process::exit(65);
        }
    }
    if std::env::args().any(|a| a == "--times") {
        eprintln!("times {:.2} {:.2}", start.elapsed().as_secs_f64() * 1e3, disk.time.get().as_secs_f64() * 1e3);
    }
}

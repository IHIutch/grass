//! Compiles small stylesheets for the fuzzers in `gates/fuzz/`, which keep
//! one process running because starting one per case is slow.
//!
//! A request is `<engine> <mode> <number of files>\n` and then, for each file,
//! `<path> <bytes>\n` and its text. The first file is the entry. The answer is
//! `<status> <bytes>\n` and the messages, each with a zero byte after it,
//! then the map in the mode `all`, with a zero
//! byte after it, and then the CSS or the error. The status is one of css, error, refused and
//! panic. Both engines of a comparison have the host in host.rs, for which there
//! are the files whose names start with `host:`. A file named
//! `style:compressed` asks for compressed CSS.

use std::{
    io::{BufRead, Write},
    panic::AssertUnwindSafe,
    path::Path,
};

use crate::{add, Input, MemFs, Mode};

/// The next line of a request, or `None` at the end of the input.
fn line(from: &mut impl BufRead) -> Option<String> {
    let mut line = String::new();
    (from.read_line(&mut line).unwrap() > 0).then(|| line.trim_end().to_owned())
}

fn answer(from: &mut impl BufRead, request: &str) -> (&'static str, String) {
    let mut words = request.split(' ');
    let [engine, mode, count] = [(); 3].map(|()| words.next().unwrap());
    let mut input = Input {
        mode: crate::parse_mode(mode),
        grass: MemFs::default(),
        new: new_engine::FileTree::default(),
        entry: String::new(),
        load_paths: Vec::new(),
        directory: String::new(),
        host: true,
        compressed: false,
    };
    for _ in 0..count.parse().unwrap() {
        let header = line(from).unwrap();
        let (path, bytes) = header.rsplit_once(' ').unwrap();
        let mut text = vec![0; bytes.parse().unwrap()];
        from.read_exact(&mut text).unwrap();
        input.compressed |= path.ends_with("/style:compressed");
        add(&mut input, Path::new(path), text);
        input.grass.dirs.extend(Path::new(path).parent().map(Path::to_owned));
        if input.entry.is_empty() {
            path.clone_into(&mut input.entry);
        }
    }
    let both = |input: &mut Input| {
        let answer = input.answer(engine);
        if input.mode == Mode::All {
            // The map may not change the rest.
            input.mode = Mode::Verbose;
            let other = input.answer(engine);
            assert!(answer.css == other.css && answer.messages == other.messages, "the map changes the output");
        }
        answer
    };
    let maps = input.mode.maps();
    match std::panic::catch_unwind(AssertUnwindSafe(|| both(&mut input))) {
        Ok(answer) => {
            let mut messages: String = answer.messages.iter().flat_map(|m| [m, "\0"]).collect();
            match answer.css {
                Ok(css) => {
                    if let Some(map) = answer.map.filter(|_| maps) {
                        messages += &map();
                        messages.push('\0');
                    }
                    ("css", messages + &css)
                }
                Err(e) if e.starts_with("unsupported") => ("refused", e),
                Err(e) => ("error", messages + &e),
            }
        }
        Err(p) => {
            let text = p.downcast_ref::<String>().cloned();
            ("panic", text.or(p.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default())
        }
    }
}

pub fn run() {
    std::panic::set_hook(Box::new(|_| {}));
    let work = || {
        let (mut from, mut to) = (std::io::stdin().lock(), std::io::stdout().lock());
        while let Some(request) = line(&mut from) {
            let (status, text) = answer(&mut from, &request);
            write!(to, "{status} {}\n{text}", text.len()).unwrap();
            to.flush().unwrap();
        }
    };
    std::thread::Builder::new().stack_size(256 << 20).spawn(work).unwrap().join().unwrap();
}

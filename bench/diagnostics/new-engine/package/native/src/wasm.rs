//! The border to JavaScript elsewhere. An instance runs one compile at a time. A text
//! of JSON goes over through `TEXT`: JavaScript asks for its place and fills it.

use crate::{Answer, Answered, Done, Given, Question, Settings, Style, Syntax, run, syntax};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::hash::RandomState;

thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// SAFETY: lib/wasm.cjs has both. They only read what is there, and `ask` calls `space`.
#[link(wasm_import_module = "host")]
unsafe extern "C" {
    /// Returns when the answer is in `TEXT`.
    safe fn ask(text: *const u8, length: usize);
    safe fn done(text: *const u8, length: usize);
}

/// The place for a text of this length.
#[no_mangle]
pub extern "C" fn space(length: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        *text = vec![0; length];
        text.as_mut_ptr()
    })
}

/// WebAssembly knows nothing random, but Sass has `random()`. This moves the start of
/// what the standard library uses instead.
#[no_mangle]
pub extern "C" fn vary(times: u32) {
    (0..times).for_each(|_| _ = std::hint::black_box(RandomState::new()));
}

fn read<T: for<'t> Deserialize<'t>>() -> Result<T, String> {
    serde_json::from_slice(&TEXT.take()).map_err(|e| e.to_string())
}

fn write(value: &impl Serialize, to: extern "C" fn(*const u8, usize)) {
    let text = serde_json::to_vec(value).unwrap_or_default();
    to(text.as_ptr(), text.len());
}

struct Line {
    entry: Cell<Option<(Option<String>, Syntax)>>,
}

impl crate::Line for Line {
    fn next(&self) -> Option<(Option<String>, Syntax)> {
        self.entry.take()
    }

    fn ask(&self, question: Question) -> Answered<Answer> {
        write(&question, ask);
        read::<Given>().and_then(Answer::new)
    }

    fn finish(&self, result: Done) {
        write(&result, done);
    }
}

/// Compiles what is in `TEXT`: the settings, the text and its syntax. Calls `done` with
/// the result.
#[no_mangle]
pub extern "C" fn compile() {
    let (settings, text, language) = read::<(Settings, String, String)>().expect("lib/wasm.cjs wrote it");
    let entry = Cell::new(Some((Some(text), syntax(Some(&language)))));
    run(settings, Box::new(Line { entry }), false);
}

#[derive(Serialize, Deserialize)]
pub struct Null;

/// The same as in NAPI-RS.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Part {
    A(#[serde(with = "number")] f64),
    B(String),
    C(Null),
}

/// JSON has no infinity and no NaN, and JavaScript writes -0 as 0. So these are texts in
/// a list.
mod number {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Written {
        Plain(f64),
        Odd([String; 1]),
    }

    pub fn serialize<S: Serializer>(n: &f64, to: S) -> Result<S::Ok, S::Error> {
        let name = if n.is_nan() { "NaN" } else { ["Infinity", "-Infinity"][usize::from(*n < 0.0)] };
        if n.is_finite() { Written::Plain(*n) } else { Written::Odd([name.to_owned()]) }.serialize(to)
    }

    pub fn deserialize<'t, D: Deserializer<'t>>(from: D) -> Result<f64, D::Error> {
        match Written::deserialize(from)? {
            Written::Plain(n) => Ok(n),
            Written::Odd([name]) => name.parse().map_err(serde::de::Error::custom),
        }
    }
}

/// How Dart Sass shows a URL in a browser: relative to the page if it is on the same
/// server, or else all of it. With a directory for files, the engine knows the name.
pub fn name(url: &str, style: &Style) -> String {
    let page = &style.directory;
    let start = page.find("//").map_or(0, |at| at + 2);
    let (server, directory) = page.split_at(page[start..].find('/').map_or(0, |at| start + at));
    match url.strip_prefix(server) {
        Some(path) if !server.is_empty() && path.starts_with('/') => {
            Style { directory: directory.to_owned(), ..Style::default() }.path(path)
        }
        _ if page.starts_with('/') => url.to_owned(),
        // The engine would show a path. `whole` puts the letter back.
        _ if url.starts_with("file:") => format!("\0{}", &url[1..]),
        _ => url.to_owned(),
    }
}

pub fn whole(text: String) -> String {
    text.replace("\0ile:", "file:")
}

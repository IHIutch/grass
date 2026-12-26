//! An importer that works like that of Vite 8: it looks for a file next to the
//! one that loads it and then in the load paths, and loads it with its syntax.
//! It notes everything that it is asked.

use new_engine::Edits;
use new_engine::host::{Context, Importer, Loaded, Syntax};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct Vite<'f> {
    files: &'f HashMap<PathBuf, Vec<u8>>,
    load_paths: &'f [String],
    /// Files that have another text now or are gone.
    changed: RefCell<Edits>,
    asked: RefCell<Vec<String>>,
    /// Milliseconds.
    spent: Cell<f64>,
}

impl<'f> Vite<'f> {
    pub fn new(files: &'f HashMap<PathBuf, Vec<u8>>, load_paths: &'f [String]) -> Self {
        Vite { files, load_paths, changed: Default::default(), asked: Default::default(), spent: Cell::new(0.0) }
    }

    /// Becomes a new one, for the files after some edits.
    pub fn start(&self, changed: Edits) {
        let start = Instant::now();
        *self.changed.borrow_mut() = changed;
        self.asked.borrow_mut().clear();
        self.spent.set(start.elapsed().as_secs_f64() * 1e3);
    }

    pub fn asked(&self) -> (Vec<String>, f64) {
        (self.asked.borrow().clone(), self.spent.get())
    }

    fn text(&self, path: &str) -> Option<String> {
        let changed = self.changed.borrow();
        let text = match changed.iter().find(|edit| edit.0 == path) {
            Some((_, text)) => text.as_ref(),
            None => self.files.get(Path::new(path)),
        };
        text.map(|text| String::from_utf8(text.clone()).unwrap())
    }

    fn has(&self, path: &str) -> bool {
        let changed = self.changed.borrow();
        let edit = changed.iter().find(|edit| edit.0 == path);
        edit.map_or_else(|| self.files.contains_key(Path::new(path)), |edit| edit.1.is_some())
    }

    /// The stylesheet that a path without `_` and the ending means.
    fn file(&self, path: &str, import: bool) -> Result<Option<String>, String> {
        let (dir, name) = path.rsplit_once('/').unwrap();
        let end = [".scss", ".sass", ".css"].into_iter().find(|end| name.ends_with(end));
        let stem = name.strip_suffix(end.unwrap_or("")).unwrap();
        for only in [".import", ""].into_iter().skip(usize::from(!import)) {
            for ends in [&[".sass", ".scss"][..], &[".css"]] {
                let ends = if end.is_some() { end.as_slice() } else { ends };
                let all = ends.iter().flat_map(|end| ["_", ""].map(|start| format!("{dir}/{start}{stem}{only}{end}")));
                let mut found = all.filter(|path| self.has(path));
                match (found.next(), found.next()) {
                    (Some(_), Some(_)) => return Err(format!("It is not clear what {path} is.")),
                    (Some(path), None) => return Ok(Some(path)),
                    _ => {}
                }
            }
        }
        Ok(None)
    }

    fn resolve(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
        let containing = context.containing_url();
        let from = containing.and_then(|url| url.strip_prefix("file://")?.rsplit_once('/')).map(|from| from.0);
        let places = match url.strip_prefix("file://") {
            Some(path) => vec![path.to_owned()],
            None => {
                let dirs = from.into_iter().chain(self.load_paths.iter().map(|path| &path[..]));
                dirs.map(|dir| format!("{dir}/{url}")).collect()
            }
        };
        for path in places {
            let path = crate::normalize(Path::new(&path));
            for path in [path.clone(), path.join("index")] {
                if let Some(found) = self.file(path.to_str().unwrap(), context.from_import)? {
                    return Ok(Some(format!("file://{found}")));
                }
            }
        }
        Ok(None)
    }

    fn timed<T>(&self, question: impl FnOnce() -> String, answer: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        self.asked.borrow_mut().push(question());
        let answer = answer();
        self.spent.set(self.spent.get() + start.elapsed().as_secs_f64() * 1e3);
        answer
    }
}

impl Importer for Vite<'_> {
    fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
        let question = || format!("{url} from {:?}, {}", context.containing_url(), context.from_import);
        self.timed(question, || self.resolve(url, context))
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        self.timed(
            || format!("load {url}"),
            || {
                let path = url.strip_prefix("file://").unwrap();
                let syntax = match path.rsplit_once('.') {
                    Some((_, "sass")) => Syntax::Sass,
                    Some((_, "css")) => Syntax::Css,
                    _ => Syntax::Scss,
                };
                Ok(self.text(path).map(|text| Loaded { text, syntax, source_map_url: Some(path.to_owned()) }))
            },
        )
    }
}

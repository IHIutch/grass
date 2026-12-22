//! The source files of a compile, already in memory, the rules by which
//! `@use` and `@import` find them, and where in them a piece of code is.

use crate::values::{error, hash_bytes, mix, unsupported, Span, R};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

#[derive(Default)]
struct PathHasher(u64);

impl Hasher for PathHasher {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = mix(self.0 ^ hash_bytes(bytes), 11);
    }
    fn write_u8(&mut self, _: u8) {}
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Source files, already in memory.
#[derive(Default)]
pub struct FileTree {
    files: HashMap<String, Vec<u8>, BuildHasherDefault<PathHasher>>,
    /// Whether any file is only for `@import`.
    import_only: bool,
}

impl FileTree {
    pub fn insert(&mut self, path: String, bytes: Vec<u8>) {
        self.import_only |= path.contains(".import.");
        self.files.insert(path, bytes);
    }

    pub(crate) fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    pub(crate) fn get(&self, path: &str) -> &[u8] {
        &self.files[path]
    }

    /// The file that `@import "url"` or `@use "url"` names in the file `from`.
    pub(crate) fn resolve(&self, from: &str, load_paths: &[String], url: &str, import: bool) -> R<String> {
        let dir = from.rfind('/').map_or("", |i| if i == 0 { "/" } else { &from[..i] });
        for dir in std::iter::once(dir).chain(load_paths.iter().map(|p| &p[..])) {
            if let Some(found) = self.resolve_in(dir, url, import)? {
                return Ok(found);
            }
        }
        error("Can't find stylesheet to import.")
    }

    fn resolve_in(&self, dir: &str, url: &str, import: bool) -> R<Option<String>> {
        // Nothing to normalize: the directory of a known file and plain names.
        if dir.len() > 1 && !url.is_empty() && !url.starts_with('/') && !url.ends_with('/') && !url.contains("//") && !url.contains("./") {
            let mut path = String::with_capacity(dir.len() + url.len() + 8);
            for part in [dir, "/", url] {
                path.push_str(part);
            }
            if let Some(found) = self.resolve_partial(&path, import)? {
                return Ok(Some(found));
            }
        }
        let dir = if url.starts_with('/') { "/" } else { dir };
        let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        for part in url.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.last().is_some_and(|p| *p != "..") {
                        parts.pop();
                    } else {
                        parts.push("..");
                    }
                }
                _ => parts.push(part),
            }
        }
        let root = if dir.starts_with('/') { "/" } else { "" };
        let path = format!("{root}{}", parts.join("/"));
        if !url.ends_with('/') {
            if let Some(found) = self.resolve_partial(&path, import)? {
                return Ok(Some(found));
            }
        }
        if [".scss", ".sass", ".css"].iter().any(|e| path.ends_with(e)) {
            return Ok(None);
        }
        self.resolve_partial(&format!("{path}/index"), import)
    }

    fn resolve_partial(&self, path: &str, import: bool) -> R<Option<String>> {
        let at = path.rfind('/').map_or(0, |i| i + 1);
        let (dir, name) = path.split_at(at);
        if import && self.import_only {
            let stem = name.rsplit_once('.').filter(|p| matches!(p.1, "scss" | "sass" | "css")).map_or(name, |p| p.0);
            for ext in ["scss", "sass", "css"] {
                let at = |prefix| self.has(&format!("{dir}{prefix}{stem}.import.{ext}"));
                if at("_") || at("") {
                    return unsupported("import-only files");
                }
            }
        }
        let exact = [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e));
        let mut buf = String::with_capacity(path.len() + 8);
        let mut found: Vec<String> = Vec::new();
        for ext in if exact { &[""][..] } else { &[".sass", ".scss", ".css"] } {
            if *ext == ".css" && !found.is_empty() {
                break;
            }
            for prefix in ["_", ""] {
                buf.clear();
                for part in [dir, prefix, name, ext] {
                    buf.push_str(part);
                }
                if self.has(&buf) {
                    found.push(buf.clone());
                }
            }
        }
        if found.len() > 1 {
            let files = found.join("\n  ");
            return error(format!("It's not clear which file to import. Found:\n  {files}"));
        }
        let found = found.pop();
        match &found {
            Some(f) if f.ends_with(".sass") => unsupported(format!("the indented syntax ({f})")),
            Some(f) if !f.ends_with(".scss") => unsupported(format!("importing {f}")),
            _ => Ok(found),
        }
    }
}

/// The files that were loaded, one after the other. A position anywhere in the
/// program is one offset in this text.
#[derive(Default)]
pub struct Sources<'a> {
    all: Vec<Source<'a>>,
}

/// A line and a column, both from zero. Columns count UTF-16 units.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct At {
    pub line: usize,
    pub column: usize,
}

pub(crate) fn width(text: &str) -> usize {
    if text.is_ascii() { text.len() } else { text.encode_utf16().count() }
}

/// A text with the places where its lines start.
#[derive(Clone)]
pub(crate) struct Lines<'a> {
    text: &'a str,
    starts: Rc<[u32]>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Lines<'a> {
        let mut starts = Vec::with_capacity(text.len() / 24 + 1);
        starts.push(0);
        for (i, part) in text.as_bytes().chunks(16).enumerate() {
            if part.iter().fold(false, |found, &b| found | (b == b'\n')) {
                let ends = part.iter().enumerate().filter(|(_, &b)| b == b'\n');
                starts.extend(ends.map(|(at, _)| (i * 16 + at) as u32 + 1));
            }
        }
        Lines { text, starts: starts.into() }
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn line(&self, n: usize) -> &'a str {
        let end = self.starts.get(n + 1).map_or(self.text.len(), |&next| next as usize - 1);
        &self.text[self.starts[n] as usize..end]
    }

    pub fn at(&self, offset: usize) -> At {
        let line = self.starts.partition_point(|&s| s as usize <= offset) - 1;
        At { line, column: width(&self.text[self.starts[line] as usize..offset]) }
    }
}

/// Finds places one after the other, mostly close to each other.
pub(crate) struct Placer<'e, 'a> {
    sources: &'e Sources<'a>,
    /// String ids of the paths of the files so far.
    pub files: Vec<u32>,
    /// Its number for each source, or NONE.
    numbers: Vec<u32>,
    /// The lines of the last file.
    lines: Rc<[u32]>,
    ascii: bool,
    now: u32,
    file: std::ops::Range<u32>,
    /// The last line and where it is.
    line: u32,
    at: std::ops::Range<u32>,
}

impl<'e, 'a> Placer<'e, 'a> {
    pub fn new(sources: &'e Sources<'a>) -> Self {
        let numbers = vec![u32::MAX; sources.all.len()];
        Placer { sources, files: Vec::new(), numbers, lines: Rc::new([]), ascii: true, now: 0, file: 0..0, line: 0, at: 0..0 }
    }

    /// The number of the file that holds an offset, its line and its column.
    #[inline]
    pub fn place(&mut self, offset: u32) -> [u32; 3] {
        if !self.at.contains(&offset) {
            self.go_to(offset);
        }
        let mut column = offset - self.at.start;
        if !self.ascii {
            let source = self.sources.at(offset);
            column = width(&source.text[(self.at.start - source.start) as usize..(offset - source.start) as usize]) as u32;
        }
        [self.now, self.line, column]
    }

    fn go_to(&mut self, offset: u32) {
        if !self.file.contains(&offset) {
            let i = self.sources.all.partition_point(|s| s.start <= offset) - 1;
            let source = &self.sources.all[i];
            if self.numbers[i] == u32::MAX {
                // Copies of a file are one file.
                let known = self.files.iter().position(|&f| f == source.path);
                self.numbers[i] = known.unwrap_or(self.files.len()) as u32;
                if known.is_none() {
                    self.files.push(source.path);
                }
            }
            self.now = self.numbers[i];
            self.lines = source.lines.get_or_init(|| Lines::new(source.text).starts).clone();
            self.ascii = source.text.is_ascii();
            self.file = source.start..source.start + source.text.len() as u32 + 1;
        }
        let inside = offset - self.file.start;
        let next = self.lines.partition_point(|&s| s <= inside);
        self.line = next as u32 - 1;
        let end = self.lines.get(next).map_or(self.file.end, |&end| self.file.start + end);
        self.at = self.file.start + self.lines[next - 1]..end;
    }
}

struct Source<'a> {
    /// Where its lines start, once a message needs that.
    lines: OnceCell<Rc<[u32]>>,
    start: u32,
    /// String id of its path. Each module that loads a file has its own copy.
    path: u32,
    text: &'a str,
}

impl<'a> Sources<'a> {
    /// Adds a file. Returns the offset where it starts.
    pub(crate) fn add(&mut self, path: u32, text: &'a str) -> u32 {
        let start = self.all.last().map_or(0, |s| s.start + s.text.len() as u32 + 1);
        self.all.push(Source { lines: OnceCell::new(), start, path, text });
        start
    }

    /// The file that holds an offset.
    fn at(&self, offset: u32) -> &Source<'a> {
        &self.all[self.all.partition_point(|s| s.start <= offset) - 1]
    }

    /// The file that holds an offset: its path, its text and where the offset
    /// is in it.
    pub(crate) fn find(&self, offset: u32) -> (u32, &'a str, usize) {
        let source = self.at(offset);
        (source.path, source.text, (offset - source.start) as usize)
    }

    /// The path and the lines of the file that holds an offset, and where the
    /// offset is in them.
    pub(crate) fn place(&self, offset: u32) -> (u32, Lines<'a>, At) {
        let source = self.at(offset);
        let starts = source.lines.get_or_init(|| Lines::new(source.text).starts).clone();
        let lines = Lines { text: source.text, starts };
        let at = lines.at((offset - source.start) as usize);
        (source.path, lines, at)
    }

    /// The source a span covers.
    pub(crate) fn text(&self, span: Span) -> &'a str {
        let (_, text, start) = self.find(span.0);
        &text[start..start + (span.1 - span.0) as usize]
    }

    /// The source of the same file from an offset on.
    pub(crate) fn after(&self, offset: u32) -> &'a str {
        let (_, text, start) = self.find(offset);
        &text[start..]
    }

    /// The source of the same file before a span.
    pub(crate) fn before(&self, span: Span) -> &'a str {
        let (_, text, start) = self.find(span.0);
        &text[..start]
    }

    /// Whether a comment stays on the line of what is printed before it, or
    /// of the block that it is the first thing in. The same place in two
    /// copies of a file counts as one.
    pub(crate) fn trails(&self, comment: Span, before: Span) -> bool {
        let (a, b) = (self.at(before.1), self.at(comment.0));
        if a.path != b.path {
            return false;
        }
        let (start, end) = ((before.0 - a.start) as usize, (before.1 - a.start) as usize);
        let (from, to) = ((comment.0 - b.start) as usize, (comment.1 - b.start) as usize);
        let text = a.text.as_bytes();
        if start > from || to > end {
            return !text[end.min(from)..end.max(from)].contains(&b'\n');
        }
        // It is inside, so the last brace before it counts instead. The same
        // comment twice in a row is no such case.
        let since = text[start..from].iter().rev().take_while(|&&b| b != b'{');
        start != from && !since.into_iter().any(|&b| b == b'\n')
    }
}

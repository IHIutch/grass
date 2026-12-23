//! The source files of a compile, already in memory, the rules by which
//! `@use` and `@import` find them, and where in them a piece of code is.

use crate::values::{error, error_at, hash_bytes, mix, unsupported, Marks, Span, Values, R};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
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
        if url.is_empty() {
            return unsupported("an empty URL");
        }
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

/// Where the files of a compile come from, and those it loaded.
pub struct Files<'a> {
    tree: &'a FileTree,
    load_paths: &'a [String],
    pub sources: Sources<'a>,
}

/// A file that was loaded.
#[derive(Clone, Copy)]
pub struct File<'a> {
    /// String id of its path.
    pub path: u32,
    pub text: &'a str,
    /// Where it starts in the program.
    pub base: u32,
}

impl<'a> Files<'a> {
    pub fn new(tree: &'a FileTree, load_paths: &'a [String]) -> Self {
        Files { tree, load_paths, sources: Sources::default() }
    }

    pub fn has(&self, path: &str) -> bool {
        self.tree.has(path)
    }

    /// The path of the file that `@import "url"` or `@use "url"` names in the
    /// file `from`.
    pub fn find(&self, v: &mut Values, from: u32, url: u32, import: bool) -> R<u32> {
        let path = self.tree.resolve(v.text(from), self.load_paths, v.text(url), import)?;
        Ok(v.intern(&path))
    }

    /// Whether a file has this text anywhere.
    pub fn mentions(&self, v: &Values, path: u32, what: &[u8]) -> bool {
        self.tree.get(v.text(path)).windows(what.len()).any(|w| w == what)
    }

    /// Loads a file that exists. Each module and each `@import` in a block gets
    /// a copy of its own.
    pub fn open(&mut self, v: &mut Values<'a>, path: u32) -> R<File<'a>> {
        let bytes = self.tree.get(v.text(path));
        match std::str::from_utf8(bytes) {
            Ok(text) => Ok(File { path, text, base: self.sources.add(path, text) }),
            Err(_) if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) => unsupported("UTF-16"),
            Err(e) => {
                let shown = v.intern(&String::from_utf8_lossy(bytes));
                let at = self.sources.add(path, v.text(shown)) + e.valid_up_to() as u32;
                error_at("Invalid UTF-8.", Marks::at(Span(at, at)))
            }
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

/// The places of the newlines in a text, found eight bytes at a time.
pub(crate) struct Newlines<'t> {
    text: &'t [u8],
    /// Where the next eight bytes start.
    next: usize,
    /// The highest bit of each of the last eight that is a newline.
    found: u64,
}

impl<'t> Newlines<'t> {
    pub fn new(text: &'t [u8]) -> Self {
        Newlines { text, next: 0, found: 0 }
    }

    #[inline]
    pub fn next(&mut self) -> Option<usize> {
        while self.found == 0 {
            let rest = &self.text[self.next.min(self.text.len())..];
            let eight = match rest.first_chunk::<8>() {
                Some(eight) => *eight,
                None if rest.is_empty() => return None,
                None => {
                    let mut last = [0; 8];
                    last[..rest.len()].copy_from_slice(rest);
                    last
                }
            };
            const LOW: u64 = u64::from_ne_bytes([0x7f; 8]);
            // Zero where there is a newline.
            let other = u64::from_le_bytes(eight) ^ u64::from_ne_bytes([b'\n'; 8]);
            self.found = !(((other & LOW) + LOW) | other | LOW);
            self.next += 8;
        }
        let at = self.next - 8 + self.found.trailing_zeros() as usize / 8;
        self.found &= self.found - 1;
        Some(at)
    }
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
        let mut newlines = Newlines::new(text.as_bytes());
        while let Some(at) = newlines.next() {
            starts.push(at as u32 + 1);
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

/// Finds places one after the other, mostly close to one of the last two.
pub(crate) struct Placer<'e, 'a> {
    sources: &'e Sources<'a>,
    /// String ids of the paths of the files so far.
    pub files: Vec<u32>,
    /// Its number for each source, or NONE.
    numbers: Vec<u32>,
    /// A line of one file, and one of the file before it: a value and the
    /// place that uses it often take turns.
    now: Line<'e>,
    before: Line<'e>,
}

/// A line of a file.
#[derive(Clone, Default)]
struct Line<'e> {
    /// Where the line and the file are in the program.
    at: Range<u32>,
    file: Range<u32>,
    text: &'e str,
    ascii: bool,
    /// Where the lines of the file start.
    lines: &'e [u32],
    /// The number of the file and that of the line.
    of: u32,
    number: u32,
}

impl<'e, 'a> Placer<'e, 'a> {
    pub fn new(sources: &'e Sources<'a>) -> Self {
        let numbers = vec![u32::MAX; sources.all.len()];
        Placer { sources, files: Vec::new(), numbers, now: Line::default(), before: Line::default() }
    }

    /// The number of the file that holds an offset, its line and its column.
    #[inline]
    pub fn place(&mut self, offset: u32) -> [u32; 3] {
        if !self.now.at.contains(&offset) {
            if !self.now.file.contains(&offset) {
                std::mem::swap(&mut self.now, &mut self.before);
                if !self.now.file.contains(&offset) {
                    self.open(offset);
                }
            }
            if !self.now.at.contains(&offset) {
                self.now.go_to(offset);
            }
        }
        let line = &self.now;
        let mut column = offset - line.at.start;
        if !line.ascii {
            column = width(&line.text[(line.at.start - line.file.start) as usize..(offset - line.file.start) as usize]) as u32;
        }
        [line.of, line.number, column]
    }

    /// Goes to the start of the file that holds an offset.
    fn open(&mut self, offset: u32) {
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
        self.now = Line {
            at: 0..0,
            file: source.start..source.start + source.text.len() as u32 + 1,
            text: source.text,
            ascii: *source.ascii.get_or_init(|| source.text.is_ascii()),
            lines: source.lines.get_or_init(|| Lines::new(source.text).starts),
            of: self.numbers[i],
            number: 0,
        };
    }
}

impl Line<'_> {
    /// Goes to the line of the same file that holds an offset.
    #[inline]
    fn go_to(&mut self, offset: u32) {
        let inside = offset - self.file.start;
        // It is often one of the next.
        let mut next = self.number as usize + 1;
        let end = |next: usize| self.lines.get(next).copied().unwrap_or(u32::MAX);
        if offset >= self.at.start && end(next + 4) > inside {
            while end(next) <= inside {
                next += 1;
            }
        } else {
            next = self.lines.partition_point(|&s| s <= inside);
        }
        self.number = next as u32 - 1;
        let end = self.lines.get(next).map_or(self.file.end, |&end| self.file.start + end);
        self.at = self.file.start + self.lines[next - 1]..end;
    }
}

struct Source<'a> {
    /// Where its lines start, once a message needs that.
    lines: OnceCell<Rc<[u32]>>,
    ascii: OnceCell<bool>,
    start: u32,
    /// String id of its path. Each module that loads a file has its own copy.
    path: u32,
    text: &'a str,
}

impl<'a> Sources<'a> {
    /// Adds a file. Returns the offset where it starts.
    pub(crate) fn add(&mut self, path: u32, text: &'a str) -> u32 {
        let start = self.all.last().map_or(0, |s| s.start + s.text.len() as u32 + 1);
        self.all.push(Source { lines: OnceCell::new(), ascii: OnceCell::new(), start, path, text });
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

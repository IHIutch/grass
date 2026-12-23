//! The source files of a compile, already in memory, the rules by which
//! `@use` and `@import` find them, and where in them a piece of code is.

use crate::host::Host;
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

    /// The file that `@import "url"` or `@use "url"` names, seen from a
    /// directory.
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
            Some(f) if f.ends_with(".css") => unsupported(format!("importing {f}")),
            _ => Ok(found),
        }
    }
}

/// Where the files of a compile come from, and those it loaded.
pub struct Files<'a> {
    tree: &'a FileTree,
    load_paths: &'a [String],
    host: &'a Host<'a>,
    hosted: Vec<Hosted<'a>>,
    pub sources: Sources<'a>,
}

/// A file that an importer of the host loaded.
struct Hosted<'a> {
    /// String id of its URL, or of its path if that is a `file:` URL.
    path: u32,
    importer: usize,
    text: &'a str,
    source_map_url: Option<String>,
}

/// A file that was loaded.
#[derive(Clone, Copy)]
pub struct File<'a> {
    /// String id of its path.
    pub path: u32,
    pub text: &'a str,
    /// Where it starts in the program.
    pub base: u32,
    /// Whether it is written in the indented syntax.
    pub indented: bool,
}

impl<'a> Files<'a> {
    pub fn new(tree: &'a FileTree, load_paths: &'a [String], host: &'a Host<'a>) -> Self {
        Files { tree, load_paths, host, hosted: Vec::new(), sources: Sources::default() }
    }

    pub fn has(&self, path: &str) -> bool {
        self.tree.has(path)
    }

    /// The path of the file that `@import "url"` or `@use "url"` names in the
    /// file `from`, and whether the URL led there from anywhere: then
    /// `Sources::asked` gets it once the program loads the file.
    pub fn find(&mut self, v: &mut Values<'a>, from: u32, url: u32, import: bool) -> R<(u32, bool)> {
        let text = v.text(url);
        if text.is_empty() {
            return unsupported("an empty URL");
        }
        let scheme = scheme(text);
        if scheme.is_some() || !self.host.importers.is_empty() {
            let normal = |c: char| c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=".contains(c);
            if !text.chars().all(normal) || scheme.is_some_and(|s| s != s.to_ascii_lowercase() || text.contains("/.")) {
                return unsupported("a URL that has to be normalized");
            }
        }
        let file = v.text(from);
        if let (None, Some(importer)) = (scheme, self.importer_of(from)) {
            let resolved = resolve_url(&url_of(file), text);
            if let Some(found) = self.ask(v, importer, &resolved, import, file)? {
                return Ok((found, false));
            }
        } else if scheme.is_none() {
            let dir = file.rfind('/').map_or("", |i| if i == 0 { "/" } else { &file[..i] });
            if let Some(found) = self.tree.resolve_in(dir, text, import)? {
                return Ok((v.intern(&found), false));
            }
        }
        for importer in 0..self.host.importers.len() {
            if let Some(found) = self.ask(v, importer, text, import, file)? {
                return Ok((found, true));
            }
        }
        if scheme == Some("file") {
            return unsupported("a file: URL");
        }
        for dir in self.load_paths.iter().filter(|_| scheme.is_none()) {
            if let Some(found) = self.tree.resolve_in(dir, text, import)? {
                return Ok((v.intern(&found), true));
            }
        }
        error("Can't find stylesheet to import.")
    }

    fn importer_of(&self, path: u32) -> Option<usize> {
        self.hosted.iter().find(|h| h.path == path).map(|h| h.importer)
    }

    /// Asks an importer of the host for the module that `url` names in `file`,
    /// and loads it.
    fn ask(&mut self, v: &mut Values<'a>, importer: usize, url: &str, import: bool, file: &str) -> R<Option<u32>> {
        let secret = |scheme: Option<&str>| scheme.is_some_and(|s| self.host.importers[importer].is_non_canonical(s));
        let containing = (scheme(url).is_none() || secret(scheme(url))).then(|| url_of(file));
        let answer = self.host.canonicalize(importer, url, import, containing.as_deref());
        let Some(found) = answer.or_else(error)? else { return Ok(None) };
        if scheme(&found).is_none() || secret(scheme(&found)) || found.starts_with("file:") && !found.starts_with("file:///") {
            return unsupported(format!("the canonical URL {found}"));
        }
        let path = found.strip_prefix("file://").unwrap_or(&found);
        if path.starts_with('/') && path.contains('%') {
            return unsupported(format!("the canonical URL {found}"));
        }
        let path = v.intern(path);
        if self.importer_of(path).is_none() {
            if self.sources.all.iter().any(|s| s.path == path) {
                return unsupported("a file that an importer loads again");
            }
            let Some(loaded) = self.host.load(importer, &found).or_else(error)? else {
                return error("Can't find stylesheet to import.");
            };
            let text = v.intern(&loaded.text);
            self.hosted.push(Hosted { path, importer, text: v.text(text), source_map_url: loaded.source_map_url });
        }
        Ok(Some(path))
    }

    /// What the source map calls a file.
    pub fn source_map_url(&self, v: &Values, path: u32) -> String {
        match self.hosted.iter().find(|h| h.path == path) {
            Some(hosted) => hosted.source_map_url.clone().unwrap_or_else(|| data_url(hosted.text)),
            None => v.text(path).to_owned(),
        }
    }

    fn bytes(&self, v: &Values, path: u32) -> &'a [u8] {
        match self.hosted.iter().find(|h| h.path == path) {
            Some(hosted) => hosted.text.as_bytes(),
            None => self.tree.get(v.text(path)),
        }
    }

    /// Whether a file has this text anywhere.
    pub fn mentions(&self, v: &Values, path: u32, what: &[u8]) -> bool {
        self.bytes(v, path).windows(what.len()).any(|w| w == what)
    }

    /// Loads a file that exists. Each module and each `@import` in a block gets
    /// a copy of its own.
    pub fn open(&mut self, v: &mut Values<'a>, path: u32) -> R<File<'a>> {
        let bytes = self.bytes(v, path);
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                let indented = v.text(path).ends_with(".sass") && self.importer_of(path).is_none();
                Ok(File { path, text, base: self.sources.add(path, text), indented })
            }
            Err(_) if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) => unsupported("UTF-16"),
            Err(e) => {
                let shown = v.intern(&String::from_utf8_lossy(bytes));
                let at = self.sources.add(path, v.text(shown)) + e.valid_up_to() as u32;
                error_at("Invalid UTF-8.", Marks::at(Span(at, at)))
            }
        }
    }
}

/// The scheme of a URL, if it is not relative.
fn scheme(url: &str) -> Option<&str> {
    let end = url.find([':', '/', '?', '#'])?;
    url[end..].starts_with(':').then(|| &url[..end])
}

/// The URL of a file with this path. The path of one that is no file on disk
/// is a URL already.
fn url_of(path: &str) -> String {
    if path.starts_with('/') { format!("file://{path}") } else { path.to_owned() }
}

/// A relative URL seen from another URL, exactly as Dart does it.
fn resolve_url(from: &str, url: &str) -> String {
    let start = scheme(from).map_or(0, |s| s.len() + 1);
    let root = match from[start..].strip_prefix("//") {
        Some(rest) => start + 2 + rest.find('/').unwrap_or(rest.len()),
        None => start,
    };
    if url.starts_with("//") {
        return format!("{}{url}", &from[..start]);
    }
    let (root, path) = from.split_at(root);
    let path = path.split(['?', '#']).next().unwrap();
    let (mut rest, mut end) = (url, path.rfind('/'));
    if url.starts_with('/') {
        end = None;
    }
    // Each `../` takes one directory away, but not the last one.
    while let (Some(at), Some(shorter)) = (end.filter(|&at| at > 0), rest.strip_prefix("../")) {
        let Some(before) = path[..at].rfind('/') else { break };
        (rest, end) = (shorter, Some(before));
    }
    let merged = format!("{}{rest}", end.map_or("", |at| &path[..=at]));
    let (merged, query) = merged.split_at(merged.find(['?', '#']).unwrap_or(merged.len()));
    if !merged.split('/').any(|part| matches!(part, "." | "..")) {
        return format!("{root}{merged}{query}");
    }
    let mut parts: Vec<&str> = Vec::new();
    let mut slash = false;
    for part in merged.split('/') {
        slash = matches!(part, "." | "..");
        match part {
            "." => {}
            ".." if root.is_empty() && parts.last().is_none_or(|p| *p == "..") => {
                parts.push(part);
                slash = false;
            }
            ".." => {
                if parts.pop().is_some() && parts.is_empty() && !root.is_empty() {
                    parts.push("");
                }
            }
            _ => parts.push(part),
        }
    }
    if slash {
        parts.push("");
    }
    format!("{root}{}{query}", parts.join("/"))
}

/// A URL that holds a whole text.
fn data_url(text: &str) -> String {
    let mut url = "data:;charset=utf-8,".to_owned();
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => url.push(b as char),
            _ if b"-_.!~*'();/?:@&=+$,".contains(&b) => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// The files that were loaded, one after the other. A position anywhere in the
/// program is one offset in this text.
#[derive(Default)]
pub struct Sources<'a> {
    all: Vec<Source<'a>>,
    /// The URLs that were not relative to the file they were in, and the paths
    /// of what they led to: string ids.
    pub asked: Vec<(u32, u32)>,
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
        // Seldom does a carriage return stand alone and end a line too.
        let bytes = text.as_bytes();
        if bytes.contains(&b'\r') {
            let alone = |i: &usize| bytes[*i] == b'\r' && bytes.get(i + 1) != Some(&b'\n');
            starts.extend((0..bytes.len()).filter(alone).map(|i| i as u32 + 1));
            starts.sort_unstable();
        }
        Lines { text, starts: starts.into() }
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn line(&self, n: usize) -> &'a str {
        let end = self.starts.get(n + 1).map_or(self.text.len(), |&next| next as usize);
        let line = &self.text[self.starts[n] as usize..end];
        // A carriage return that ends it stays.
        line.strip_suffix('\n').unwrap_or(line)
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

    /// What the trace of a message calls a file: the shortest URL that led to
    /// it, with the name that it really has.
    pub(crate) fn asked_for(&self, v: &Values, path: u32) -> Option<String> {
        let urls = self.asked.iter().filter(|a| a.1 == path).map(|a| v.text(a.0));
        let url = urls.min_by_key(|url| url.len() - scheme(url).map_or(0, |s| s.len() + 1))?;
        let file = v.text(path);
        Some(resolve_url(url, file.rsplit(['/', ':']).next().unwrap()))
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

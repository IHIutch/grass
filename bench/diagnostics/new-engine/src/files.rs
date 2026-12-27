//! The source files of a compile, already in memory, the rules by which
//! `@use` and `@import` find them, and where in them a piece of code is.

use crate::host::{Host, Loaded, Syntax};
use crate::values::{Marks, NONE, R, Span, Table, Values, error, error_at};
use crate::{Options, url};
use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

/// Source files, already in memory.
#[derive(Clone, Default)]
pub struct FileTree {
    files: Table<String, Vec<u8>>,
    /// Paths without the `_` and the ending of the file, and which of `ENDINGS`
    /// there are.
    stems: Table<String, u8>,
    import_only: bool,
}

/// What a URL leaves out, in the order in which Sass looks for it.
const ENDINGS: [(&str, &str); 6] =
    [("_", ".sass"), ("", ".sass"), ("_", ".scss"), ("", ".scss"), ("_", ".css"), ("", ".css")];

/// A path before and after the start of the file name.
fn split_name(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |i| i + 1))
}

impl FileTree {
    pub fn insert(&mut self, path: String, bytes: Vec<u8>) {
        self.import_only |= path.contains(".import.");
        self.each_stem(&path, |names, bit| *names |= bit);
        self.files.insert(path, bytes);
    }

    /// Does something for each name without an ending that means this file.
    fn each_stem(&mut self, path: &str, change: impl Fn(&mut u8, u8)) {
        let (dir, name) = split_name(path);
        for (i, (prefix, end)) in ENDINGS.iter().enumerate() {
            if let Some(stem) = name.strip_prefix(prefix).and_then(|name| name.strip_suffix(end)) {
                change(self.stems.entry([dir, stem].concat()).or_default(), 1 << i);
            }
        }
    }

    pub(crate) fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    pub fn remove(&mut self, path: &str) {
        self.files.remove(path);
        self.each_stem(path, |names, bit| *names &= !bit);
    }

    /// The same files without what they contain.
    fn without_text(&self) -> FileTree {
        let files = self.files.keys().map(|path| (path.clone(), Vec::new())).collect();
        FileTree { files, stems: self.stems.clone(), import_only: self.import_only }
    }

    /// The file that `@import "url"` or `@use "url"` names, seen from a
    /// directory, which `append` made.
    fn resolve_in(&self, dir: &str, url: &str, import: bool) -> R<Option<String>> {
        let mut path = String::with_capacity(dir.len() + url.len() + 8);
        if !url.starts_with('/') {
            path.push_str(dir);
        }
        append(&mut path, url);
        if let Some(found) = self.resolve_partial(&path, import)? {
            return Ok(Some(found));
        }
        if [".scss", ".sass", ".css"].iter().any(|e| path.ends_with(e)) {
            return Ok(None);
        }
        append(&mut path, "index");
        self.resolve_partial(&path, import)
    }

    fn resolve_partial(&self, path: &str, import: bool) -> R<Option<String>> {
        let (dir, name) = split_name(path);
        let exact = [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e));
        if import && self.import_only {
            let stem = if exact { name.rfind('.').unwrap() } else { name.len() };
            let found = self.resolve_partial(&format!("{dir}{}.import{}", &name[..stem], &name[stem..]), false)?;
            if found.is_some() {
                return Ok(found);
            }
        }
        let mut found: Vec<String> = Vec::new();
        if exact {
            found.extend(["_", ""].map(|prefix| [dir, prefix, name].concat()).into_iter().filter(|p| self.has(p)));
        } else if let Some(&some) = self.stems.get(path) {
            // One in plain CSS only counts if there is no other.
            let some = if some & 0b1111 != 0 { some & 0b1111 } else { some };
            let all = ENDINGS.iter().enumerate().filter(|(i, _)| some & 1 << i != 0);
            found.extend(all.map(|(_, (prefix, end))| [dir, prefix, name, end].concat()));
        }
        if found.len() > 1 {
            let files = found.join("\n  ");
            return error(format!("It's not clear which file to import. Found:\n  {files}"));
        }
        Ok(found.pop())
    }
}

/// A path without anything that leads nowhere.
fn normal(path: &str) -> String {
    let mut out = String::new();
    append(&mut out, path);
    out
}

/// Goes from one path to another one.
fn append(path: &mut String, to: &str) {
    if path.is_empty() && to.starts_with('/') {
        path.push('/');
    }
    for part in to.split('/').filter(|part| !matches!(*part, "" | ".")) {
        if part == ".." {
            let last = path.rfind('/');
            if !matches!(&path[last.map_or(0, |at| at + 1)..], "" | "..") {
                path.truncate(last.map_or(0, |at| at.max(1)));
                continue;
            }
        }
        if !path.is_empty() && !path.ends_with('/') {
            path.push('/');
        }
        path.push_str(part);
    }
}

/// Where the files of a compile come from, and those it loaded.
pub struct Files<'a> {
    tree: &'a FileTree,
    load_paths: Vec<String>,
    /// Whether it matters what is a dependency.
    quiet_deps: bool,
    /// The file that last loaded another one, and its directory.
    from: (u32, String),
    pub host: &'a Host<'a>,
    /// The files that an importer of the host loaded, by path or URL.
    hosted: Table<u32, Hosted<'a>>,
    /// Files that got another text since or are gone, by path.
    edited: Table<u32, Option<&'a [u8]>>,
    /// The names of all files if some are new or gone.
    names: Option<FileTree>,
    /// Set if another compile may follow.
    pub known: Option<Known<'a>>,
    pub sources: Sources<'a>,
}

/// What stays as it is until an edit, or until the next compile if there are
/// importers.
#[derive(Default)]
pub struct Known<'a> {
    /// What `Files::find` returned, unless there are importers.
    found: Table<(u32, u32, bool), Found>,
    texts: Table<u32, Option<&'a str>>,
    /// The text that each file had when it was used last, and the files that got
    /// another one since.
    used: Table<u32, &'a str>,
    pub changed: Vec<u32>,
}

/// The path of a file, and whether it is a dependency even if what loads it is
/// none: it is not relative to that. False if nobody wants to know.
type Found = (u32, bool);

/// A file that an importer of the host loaded.
struct Hosted<'a> {
    importer: usize,
    text: &'a str,
    loaded: Rc<Loaded>,
}

/// What the `@import` of a `url` in a block of the file `from` led to: a path
/// or NONE, and what is there.
pub struct Inlined<'a> {
    from: u32,
    url: u32,
    path: u32,
    quiet: bool,
    text: Option<&'a str>,
    syntax: Syntax,
}

/// Whether both are the same text in the same place.
pub fn same_text(a: Option<&str>, b: Option<&str>) -> bool {
    a.zip(b).map_or(a.is_none() && b.is_none(), |(a, b)| std::ptr::eq(a, b))
}

/// A file that was loaded.
#[derive(Clone, Copy)]
pub struct File<'a> {
    /// String id of its path.
    pub path: u32,
    pub text: &'a str,
    /// Where it starts in the program.
    pub base: u32,
    pub syntax: Syntax,
    /// Whether nobody wants warnings about it, because it is a dependency.
    pub quiet: bool,
}

impl<'a> Files<'a> {
    pub fn new(tree: &'a FileTree, options: &'a Options<'a>, host: &'a Host<'a>) -> Self {
        let load_paths = options.load_paths.iter().map(|path| normal(path)).collect();
        let from = (u32::MAX, String::new());
        Files {
            tree,
            load_paths,
            quiet_deps: options.quiet_deps,
            from,
            host,
            hosted: Table::default(),
            edited: Table::default(),
            names: None,
            known: None,
            sources: Sources::default(),
        }
    }

    pub fn has(&self, path: &str) -> bool {
        self.names().has(path)
    }

    fn names(&self) -> &FileTree {
        self.names.as_ref().unwrap_or(self.tree)
    }

    /// The path of the entry, which its importer loads if it has one.
    pub fn entry(&mut self, v: &mut Values<'a>, entry: &str) -> R<u32> {
        if self.host.importers.len() > self.host.listed {
            return self.take(v, self.host.listed, &url::normal(entry)?);
        }
        if self.has(entry) { Ok(v.intern(entry)) } else { error(format!("no such file: {entry}")) }
    }

    /// The file that `@import "url"` or `@use "url"` names in the file `from`.
    pub fn find(&mut self, v: &mut Values<'a>, from: u32, url: u32, import: bool) -> R<Found> {
        if let Some(&found) = self.known.as_ref().and_then(|known| known.found.get(&(from, url, import))) {
            return Ok(found);
        }
        let found = self.look_for(v, from, url, import)?;
        if let Some(known) = self.known.as_mut().filter(|_| self.host.importers.is_empty()) {
            known.found.insert((from, url, import), found);
        }
        Ok(found)
    }

    fn look_for(&mut self, v: &mut Values<'a>, from: u32, url: u32, import: bool) -> R<Found> {
        let text = v.text(url);
        let scheme = url::scheme(text);
        let path = url::path(text);
        let file = v.text(from);
        if let (None, Some(importer)) = (scheme, self.importer_of(from)) {
            let resolved = if file.is_empty() { text.to_owned() } else { url::resolve(&url::of_path(file), text) };
            if let Some(found) = self.ask(v, importer, &resolved, import, file)? {
                return Ok((found, false));
            }
        } else if scheme.is_none() {
            if self.from.0 != from {
                let dir = file.rfind('/').map_or("", |i| if i == 0 { "/" } else { &file[..i] });
                // All but the entry were found by a path that is normal. The
                // signatures of the host have none.
                let entry = self.sources.texts.iter().find(|t| !v.text(t.path).is_empty());
                let entry = entry.is_none_or(|t| t.path == from);
                self.from = (from, if entry { normal(dir) } else { dir.to_owned() });
            }
            // An empty URL is that of the file itself.
            let found = if path.is_empty() {
                self.names().resolve_partial(file, import)
            } else {
                self.names().resolve_in(&self.from.1, &path, import)
            };
            if let Some(found) = found? {
                return Ok((v.intern(&found), false));
            }
        }
        for importer in 0..self.host.listed {
            if let Some(found) = self.ask(v, importer, text, import, file)? {
                return Ok((found, self.quiet_deps));
            }
        }
        for dir in self.load_paths.iter().filter(|_| matches!(scheme, None | Some("file"))) {
            if let Some(found) = self.names().resolve_in(dir, &path, import)? {
                return Ok((v.intern(&found), self.quiet_deps));
            }
        }
        error("Can't find stylesheet to import.")
    }

    fn importer_of(&self, path: u32) -> Option<usize> {
        self.hosted.get(&path).map(|h| h.importer)
    }

    /// Whether it is deprecated that the file `from` found this one.
    pub fn is_from_working_directory(&self, v: &Values, from: u32, path: u32) -> bool {
        let importer = self.importer_of(path).filter(|_| v.text(from).is_empty());
        importer.is_some_and(|importer| self.host.importers[importer].is_working_directory())
    }

    /// Asks an importer of the host for the module that `url` names in `file`,
    /// and loads it.
    fn ask(&mut self, v: &mut Values<'a>, importer: usize, url: &str, import: bool, file: &str) -> R<Option<u32>> {
        let importers = &self.host.importers;
        let secret = |scheme: Option<&str>| scheme.is_some_and(|s| importers[importer].is_non_canonical(s));
        let relative = url::scheme(url).is_none() || secret(url::scheme(url));
        let containing = (relative && !file.is_empty()).then(|| url::of_path(file));
        let answer = self.host.canonicalize(importer, url, import, containing.as_deref());
        let Some(answer) = answer.or_else(error)? else { return Ok(None) };
        let found = url::normal(&answer)?;
        if secret(url::scheme(&found)) {
            return error(format!(
                "An importer canonicalized {url} to {found}, which uses a scheme declared as non-canonical."
            ));
        }
        self.take(v, importer, &found).map(Some)
    }

    /// Loads the module that an importer has under a URL.
    fn take(&mut self, v: &mut Values<'a>, importer: usize, url: &str) -> R<u32> {
        let path = if url.starts_with("file:///") { url::path(url) } else { url.into() };
        let path = v.intern(&path);
        // One that was loaded from the disk is known too.
        let is_known = match &self.known {
            Some(known) => known.texts.contains_key(&path),
            None => self.sources.has(path),
        };
        if !self.hosted.contains_key(&path) && !is_known {
            let Some(loaded) = self.host.load(importer, url).or_else(error)? else {
                return error("Can't find stylesheet to import.");
            };
            let used = self.known.as_ref().and_then(|known| known.used.get(&path));
            let text = match used.filter(|used| **used == loaded.text) {
                Some(used) => used,
                None => {
                    let text = v.intern(&loaded.text);
                    v.text(text)
                }
            };
            self.hosted.insert(path, Hosted { importer, text, loaded });
        }
        Ok(path)
    }

    /// What the source map calls a file.
    pub fn source_map_url(&self, v: &Values, path: u32) -> String {
        match self.hosted.get(&path) {
            Some(hosted) => hosted.loaded.source_map_url.clone().unwrap_or_else(|| url::of_text(hosted.text)),
            None => v.text(path).to_owned(),
        }
    }

    /// Gives a file another text, or takes it away.
    pub fn edit(&mut self, v: &mut Values<'a>, path: &str, bytes: Option<&[u8]>) {
        if self.has(path) != bytes.is_some() {
            self.known.iter_mut().for_each(|known| known.found.clear());
            let names = self.names.get_or_insert_with(|| self.tree.without_text());
            match bytes {
                Some(_) => names.insert(path.to_owned(), Vec::new()),
                None => names.remove(path),
            }
        }
        // The same text is in the same place.
        let kept = bytes.map(|bytes| v.keep(bytes));
        let path = v.intern(path);
        self.edited.insert(path, kept);
        self.known.iter_mut().for_each(|known| _ = known.texts.remove(&path));
    }

    /// Before the program runs again. The host may answer something else then.
    pub fn start_over(&mut self) {
        if !self.host.importers.is_empty() {
            self.hosted.clear();
            self.known.as_mut().unwrap().texts.clear();
        }
    }

    /// The text that a file has now.
    fn bytes(&self, v: &Values, path: u32) -> Option<&'a [u8]> {
        if let Some(hosted) = self.hosted.get(&path) {
            return Some(hosted.text.as_bytes());
        }
        match self.edited.get(&path) {
            Some(&edited) => edited,
            None => self.tree.files.get(v.text(path)).map(|bytes| &bytes[..]),
        }
    }

    /// The same if it is text, for a compile that others may follow.
    pub fn text(&mut self, v: &Values, path: u32) -> Option<&'a str> {
        if let Some(&text) = self.known.as_ref().unwrap().texts.get(&path) {
            return text;
        }
        let text = match self.hosted.get(&path) {
            Some(hosted) => Some(hosted.text),
            None => self.bytes(v, path).and_then(|bytes| std::str::from_utf8(bytes).ok()),
        };
        let known = self.known.as_mut().unwrap();
        known.texts.insert(path, text);
        if let Some(text) = text {
            if known.used.insert(path, text).is_some_and(|used| !std::ptr::eq(used, text)) {
                known.changed.push(path);
            }
        }
        text
    }

    /// What the `@import` of a `url` in a block led to.
    pub fn inlined(&mut self, v: &mut Values<'a>, from: u32, url: u32, found: &R<Found>) -> Inlined<'a> {
        match *found {
            Ok((path, quiet)) => {
                Inlined { from, url, path, quiet, text: self.text(v, path), syntax: self.syntax(v, path) }
            }
            Err(_) => Inlined { from, url, path: NONE, quiet: false, text: None, syntax: Syntax::Css },
        }
    }

    /// Whether it leads to the same as before.
    pub fn is_same(&mut self, v: &mut Values<'a>, before: &Inlined) -> bool {
        let found = self.find(v, before.from, before.url, true);
        let now = self.inlined(v, before.from, before.url, &found);
        now.path != NONE
            && (now.path, now.quiet, now.syntax) == (before.path, before.quiet, before.syntax)
            && same_text(now.text, before.text)
    }

    /// The syntax that a file is written in.
    pub fn syntax(&self, v: &Values, path: u32) -> Syntax {
        if let Some(hosted) = self.hosted.get(&path) {
            return hosted.loaded.syntax;
        }
        match v.text(path).rsplit_once('.') {
            Some((_, "sass")) => Syntax::Sass,
            Some((_, "css")) => Syntax::Css,
            _ => Syntax::Scss,
        }
    }

    /// Loads a file that exists. Each module and each `@import` in a block gets
    /// a copy of its own.
    pub fn open(&mut self, v: &mut Values<'a>, path: u32, quiet: bool) -> R<File<'a>> {
        let bytes = self.bytes(v, path).expect("a file that was found");
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                let base = self.sources.add(path, text);
                self.sources.texts.last_mut().unwrap().quiet = quiet;
                Ok(File { path, text, base, syntax: self.syntax(v, path), quiet })
            }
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
///
/// After an edit, what is left of the old text of a file keeps its offsets, and
/// the new part gets others at the end. So a file is a few pieces, and no place
/// that the program remembers has to move.
#[derive(Default)]
pub struct Sources<'a> {
    /// Ordered by where they start.
    all: Vec<Source>,
    texts: Vec<Text<'a>>,
    /// Where the next one starts.
    end: u32,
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

/// Where the lines of a text start. It does the same whether or not the next
/// bytes have a newline, since the CPU could not guess that. This takes about
/// half the time, which the number of instructions does not show.
pub(crate) fn line_starts(text: &str) -> Vec<u32> {
    const LOW: u64 = u64::from_ne_bytes([0x7f; 8]);
    let (words, rest) = text.as_bytes().as_chunks();
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    let (mut starts, mut len) = (vec![0; text.len() + 2], 1);
    for (i, &word) in words.iter().chain([&last]).enumerate() {
        // Zero where there is a newline, and then one bit for each.
        let other = u64::from_le_bytes(word) ^ u64::from_ne_bytes([b'\n'; 8]);
        let mut found = !(((other & LOW) + LOW) | other | LOW);
        loop {
            starts[len] = (i * 8) as u32 + found.trailing_zeros() / 8 + 1;
            len += usize::from(found != 0);
            found &= found.wrapping_sub(1);
            if found == 0 {
                break;
            }
        }
    }
    starts.truncate(len);
    starts
}

/// A text with the places where its lines start.
#[derive(Clone)]
pub(crate) struct Lines<'a> {
    text: &'a str,
    starts: Rc<[u32]>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Lines<'a> {
        let mut starts = line_starts(text);
        if starts.len() == 1 {
            // Files from the first Macs, which only have carriage returns.
            starts.extend(text.match_indices('\r').map(|r| r.0 as u32 + 1));
        }
        Lines { text, starts: starts.into() }
    }

    /// The lines that a place is in. One that ends at the start of a line is not
    /// in that, unless it is empty. Dart Sass then forgets a last line.
    pub fn around(&self, start: usize, end: usize) -> &'a str {
        let line = |at| self.starts.partition_point(|&s| s as usize <= at);
        let (next, all) = (self.starts.get(line(end)), self.text.len());
        let at_start = end > 0 && end == self.starts[line(end) - 1] as usize;
        let to = if at_start && (end > start || next.is_none()) { end } else { next.map_or(all, |&to| to as usize) };
        &self.text[self.starts[line(start) - 1] as usize..to]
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
    /// Its number for each text, or NONE.
    numbers: Vec<u32>,
    /// A line of one file, and one of the file before it: a value and the
    /// place that uses it often take turns.
    now: Line<'e>,
    before: Line<'e>,
}

/// A line of a file.
#[derive(Clone, Default)]
struct Line<'e> {
    /// The piece of the file, as offsets in the program, and what is between
    /// these and offsets in the file.
    piece: Range<u32>,
    before: u32,
    /// Where the line is in the file.
    at: Range<u32>,
    text: &'e str,
    ascii: bool,
    /// Where the lines of the file start.
    lines: &'e [u32],
    /// Which text it is of, the number of the file, or NONE as long as nothing
    /// points to it, and the number of the line.
    text_id: u32,
    of: u32,
    number: u32,
}

impl<'e, 'a> Placer<'e, 'a> {
    pub fn new(sources: &'e Sources<'a>) -> Self {
        let numbers = vec![NONE; sources.texts.len()];
        Placer { sources, files: Vec::new(), numbers, now: Line::default(), before: Line::default() }
    }

    /// The line and the column of an offset.
    pub fn place(&mut self, offset: u32) -> [u32; 2] {
        if !self.now.piece.contains(&offset) {
            std::mem::swap(&mut self.now, &mut self.before);
            if !self.now.piece.contains(&offset) {
                self.open(offset);
            }
        }
        let offset = offset.wrapping_sub(self.now.before);
        if !self.now.at.contains(&offset) {
            self.now.go_to(offset);
        }
        let line = &self.now;
        let text = &line.text[line.at.start as usize..offset as usize];
        [line.number, if line.ascii { text.len() as u32 } else { width(text) as u32 }]
    }

    /// The number of the file that holds the last place. Only files that someone
    /// asks for get one.
    pub fn file(&mut self) -> u32 {
        if self.now.of == NONE {
            let text = self.now.text_id as usize;
            let path = self.sources.texts[text].path;
            // Copies of a file are one file.
            let known = self.files.iter().position(|&f| f == path);
            if known.is_none() {
                self.files.push(path);
            }
            self.numbers[text] = known.unwrap_or(self.files.len() - 1) as u32;
            self.now.of = self.numbers[text];
        }
        self.now.of
    }

    /// Goes to the start of the file that holds an offset.
    fn open(&mut self, offset: u32) {
        let piece = self.sources.at(offset);
        let text = &self.sources.texts[piece.text as usize];
        self.now = Line {
            piece: piece.start..piece.start + piece.len + 1,
            before: piece.start.wrapping_sub(piece.from),
            at: 0..0,
            text: text.text,
            ascii: *text.ascii.get_or_init(|| text.text.is_ascii()),
            lines: text.lines(),
            text_id: piece.text,
            of: self.numbers[piece.text as usize],
            number: 0,
        };
    }
}

impl Line<'_> {
    /// Goes to the line of the same file that holds an offset in it.
    fn go_to(&mut self, inside: u32) {
        // It is often one of the next. Trying them saves time, though not instructions.
        let mut next = self.number as usize + 1;
        let end = |next: usize| self.lines.get(next).copied().unwrap_or(u32::MAX);
        if inside >= self.at.start && end(next + 4) > inside {
            while end(next) <= inside {
                next += 1;
            }
        } else {
            next = self.lines.partition_point(|&s| s <= inside);
        }
        self.number = next as u32 - 1;
        self.at = self.lines[next - 1]..end(next);
    }
}

/// A piece of a file.
#[derive(Clone, Copy)]
struct Source {
    start: u32,
    len: u32,
    /// Index into `texts`, and where in that it starts.
    text: u32,
    from: u32,
}

/// Each module that loads a file has its own copy.
struct Text<'a> {
    /// Where its lines start, once a message needs that.
    lines: OnceCell<Rc<[u32]>>,
    ascii: OnceCell<bool>,
    /// String id of its path.
    path: u32,
    text: &'a str,
    /// See `File::quiet`.
    quiet: bool,
}

impl<'a> Text<'a> {
    fn new(path: u32, text: &'a str) -> Self {
        Text { lines: OnceCell::new(), ascii: OnceCell::new(), path, text, quiet: false }
    }

    fn lines(&self) -> &Rc<[u32]> {
        self.lines.get_or_init(|| Lines::new(self.text).starts)
    }
}

impl<'a> Sources<'a> {
    /// Adds a file. Returns the offset where it starts.
    pub(crate) fn add(&mut self, path: u32, text: &'a str) -> u32 {
        let start = self.end;
        self.all.push(Source { start, len: text.len() as u32, text: self.texts.len() as u32, from: 0 });
        self.texts.push(Text::new(path, text));
        self.end = start + text.len() as u32 + 1;
        start
    }

    fn has(&self, path: u32) -> bool {
        self.texts.iter().any(|t| t.path == path)
    }

    /// The copy of a file that was added last.
    pub(crate) fn last_copy(&self) -> u32 {
        self.texts.len() as u32 - 1
    }

    /// Makes room for this much new text. Returns the offset where it starts.
    pub(crate) fn reserve(&mut self, len: u32) -> u32 {
        let start = self.end;
        self.end += len + 1;
        start
    }

    /// Gives a copy of a file another text, in which the bytes `old` became
    /// `new`. These have room at `start`.
    pub(crate) fn replace(&mut self, copy: u32, text: &'a str, old: Range<u32>, new: Range<u32>, start: u32) {
        let Text { path, quiet, .. } = self.texts[copy as usize];
        self.texts[copy as usize] = Text { quiet, ..Text::new(path, text) };
        let pieces: Vec<Source> = self.all.iter().filter(|s| s.text == copy).copied().collect();
        self.all.retain(|s| s.text != copy);
        for piece in pieces {
            let end = piece.from + piece.len;
            if piece.from < old.start {
                self.all.push(Source { len: end.min(old.start) - piece.from, ..piece });
            }
            if end > old.end {
                let from = piece.from.max(old.end);
                let start = piece.start + from - piece.from;
                self.all.push(Source { start, len: end - from, text: copy, from: from + new.end - old.end });
            }
        }
        self.all.push(Source { start, len: new.end - new.start, text: copy, from: new.start });
        self.all.sort_unstable_by_key(|s| s.start);
    }

    /// The piece that holds an offset.
    fn at(&self, offset: u32) -> Source {
        self.all[self.all.partition_point(|s| s.start <= offset) - 1]
    }

    /// The file that holds an offset: its path, its text and where the offset
    /// is in it.
    pub(crate) fn find(&self, offset: u32) -> (u32, &'a str, usize) {
        let piece = self.at(offset);
        let text = &self.texts[piece.text as usize];
        (text.path, text.text, (offset - piece.start + piece.from) as usize)
    }

    /// Whether it is in a file that nobody wants warnings about.
    pub(crate) fn is_quiet(&self, offset: u32) -> bool {
        self.texts[self.at(offset).text as usize].quiet
    }

    /// The path and the lines of the file that holds an offset, and where the
    /// offset is in them.
    pub(crate) fn place(&self, offset: u32) -> (u32, Lines<'a>, At) {
        let piece = self.at(offset);
        let text = &self.texts[piece.text as usize];
        let lines = Lines { text: text.text, starts: text.lines().clone() };
        let at = lines.at((offset - piece.start + piece.from) as usize);
        (text.path, lines, at)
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
        let (path, text, end) = self.find(before.1);
        let (other, _, from) = self.find(comment.0);
        if path != other {
            return false;
        }
        let start = (end + before.0 as usize).wrapping_sub(before.1 as usize);
        let to = from + (comment.1 - comment.0) as usize;
        let text = text.as_bytes();
        if start > from || to > end {
            return !text[end.min(from)..end.max(from)].contains(&b'\n');
        }
        // It is inside, so the last brace before it counts instead. The same
        // comment twice in a row is no such case.
        let since = text[start..from].iter().rev().take_while(|&&b| b != b'{');
        start != from && !since.into_iter().any(|&b| b == b'\n')
    }
}

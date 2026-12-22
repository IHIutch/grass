//! The source files of a compile, already in memory, the rules by which
//! `@use` and `@import` find them, and where in them a piece of code is.

use crate::values::{error, hash_bytes, mix, unsupported, R};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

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
        error(format!("Can't find stylesheet to import: {url}"))
    }

    fn resolve_in(&self, dir: &str, url: &str, import: bool) -> R<Option<String>> {
        // Nothing to normalize: the directory of a known file and plain names.
        if dir.len() > 1 && !url.is_empty() && !url.starts_with('/') && !url.contains("//") && !url.contains("./") {
            let mut path = String::with_capacity(dir.len() + url.len() + 8);
            for part in [dir, "/", url] {
                path.push_str(part);
            }
            if let Some(found) = self.resolve_partial(&path, import)? {
                return Ok(Some(found));
            }
        }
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
        if let Some(found) = self.resolve_partial(&path, import)? {
            return Ok(Some(found));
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
        let mut find = |ext: &str| -> R<Option<String>> {
            let mut found = None;
            for prefix in ["_", ""] {
                buf.clear();
                for part in [dir, prefix, name, ext] {
                    buf.push_str(part);
                }
                if self.has(&buf) {
                    if found.is_some() {
                        return error("It's not clear which file to import.");
                    }
                    found = Some(buf.clone());
                }
            }
            Ok(found)
        };
        let found = if exact {
            find("")?
        } else {
            let scss = find(".scss")?;
            if find(".sass")?.is_some() {
                return unsupported(format!("the indented syntax ({path}.sass)"));
            }
            match scss {
                Some(f) => Some(f),
                None => find(".css")?,
            }
        };
        match &found {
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

struct Source<'a> {
    start: u32,
    /// String id of its path. Each module that loads a file has its own copy.
    path: u32,
    text: &'a str,
}

/// A piece of source: the offsets of its start and its end.
#[derive(Clone, Copy)]
pub struct Span(pub u32, pub u32);

impl<'a> Sources<'a> {
    /// Adds a file. Returns the offset where it starts.
    pub(crate) fn add(&mut self, path: u32, text: &'a str) -> u32 {
        let start = self.all.last().map_or(0, |s| s.start + s.text.len() as u32 + 1);
        self.all.push(Source { start, path, text });
        start
    }

    /// The file that holds an offset.
    fn at(&self, offset: u32) -> &Source<'a> {
        &self.all[self.all.partition_point(|s| s.start <= offset) - 1]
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

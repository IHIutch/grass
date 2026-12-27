//! Files as Sass finds them, and their URLs. Paths have the form of the system.

use crate::system;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// The files on disk during one compile.
#[derive(Default)]
pub struct Disk {
    /// What is in a directory, by names in lower case. This saves looking for
    /// each of the names that a file could have. None if the system doesn't say.
    directories: RefCell<HashMap<PathBuf, Option<Names>>>,
}

type Names = HashMap<String, Vec<Name>>;

struct Name {
    name: String,
    /// None for a link or something else that has to be looked at.
    is_file: Option<bool>,
}

fn names(directory: &Path) -> Option<Names> {
    let mut names = Names::new();
    for (name, is_file) in system::entries(directory)? {
        names.entry(name.to_ascii_lowercase()).or_default().push(Name { name, is_file });
    }
    Some(names)
}

/// How the file system writes a name, if there is only one that is the same but
/// for upper and lower case. Windows also has short names, such as `PROGRA~1`.
/// None if it isn't there.
fn real_name(names: &Option<Names>, directory: &Path, name: &str) -> Option<String> {
    match names.as_ref().and_then(|names| names.get(&name.to_ascii_lowercase())).map(Vec::as_slice) {
        Some([one]) => Some(one.name.clone()),
        Some(_) => Some(name.to_owned()),
        None if name.contains('~') => system::long_name(&directory.join(name)),
        None => None,
    }
}

/// The same for a whole directory. This stays for the life of the process, like
/// in Dart Sass.
fn real_directory(path: &Path) -> PathBuf {
    static KNOWN: Mutex<Option<HashMap<PathBuf, PathBuf>>> = Mutex::new(None);
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(OsStr::to_str)) else {
        // Such as `c:\`.
        return if cfg!(windows) { path.as_os_str().to_ascii_uppercase().into() } else { path.to_owned() };
    };
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(real) = known().get_or_insert_default().get(path) {
        return real.clone();
    }
    let parent = real_directory(parent);
    let real = parent.join(real_name(&names(&parent), &parent, name).as_deref().unwrap_or(name));
    known().get_or_insert_default().insert(path.to_owned(), real.clone());
    real
}

/// A path without `.` and `..`.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => _ = out.pop(),
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

fn absolute(path: &Path) -> PathBuf {
    normal(&std::path::absolute(path).unwrap_or_else(|_| path.to_owned()))
}

/// The path that Dart Sass gives a file of a package on Windows, if none of its
/// `package.json` names it.
pub fn lower(path: &Path) -> PathBuf {
    absolute(path).to_string_lossy().to_lowercase().into()
}

/// A path as Dart Sass shows it: seen from the current directory if that has
/// fewer parts.
pub fn shown(path: &Path) -> String {
    let path = normal(path);
    let from = system::directory();
    let shared = path.components().zip(from.components()).take_while(|(a, b)| a == b).count();
    let up = from.components().count() - shared;
    let rest = path.components().skip(shared);
    let relative: PathBuf = std::iter::repeat_n(Component::ParentDir, up).chain(rest).collect();
    let shorter = shared > 0 && relative.components().count() <= path.components().count();
    system::written(&if shorter { relative } else { path })
}

pub const NOT_TEXT: &str = "Invalid UTF-8.";

/// The text of a file. Dart Sass takes the character for what is not UTF-8 as a
/// sign of it.
pub fn read(path: &Path) -> Result<String, String> {
    let text = system::read(path)?;
    if text.contains('\u{fffd}') { Err(NOT_TEXT.to_owned()) } else { Ok(text) }
}

type Found = Result<Option<PathBuf>, String>;

impl Disk {
    /// Forgets what is in directories. JavaScript ran, which may have changed it.
    pub fn forget(&self) {
        self.directories.borrow_mut().clear();
    }

    fn with_names<T>(&self, directory: &Path, get: impl FnOnce(&Option<Names>) -> T) -> T {
        let mut all = self.directories.borrow_mut();
        if !all.contains_key(directory) {
            all.insert(directory.to_owned(), names(directory));
        }
        get(&all[directory])
    }

    fn is_file(&self, path: &Path) -> bool {
        let (Some(directory), Some(name)) = (path.parent(), path.file_name().and_then(OsStr::to_str)) else {
            return false;
        };
        // The system may take other names for the same.
        if !name.is_ascii() || name.contains('~') {
            return system::is_file(path);
        }
        let known = self.with_names(directory, |names| match names.as_ref()?.get(&name.to_ascii_lowercase()) {
            None => Some(false),
            Some(same) => same.iter().find(|same| same.name == name).and_then(|same| same.is_file),
        });
        known.unwrap_or_else(|| system::is_file(path))
    }

    /// The path that Dart Sass gives a file: absolute, with its real name on
    /// systems that don't tell apart upper and lower case, but through links. One
    /// that doesn't exist stays as it is.
    pub fn canonical(&self, path: &Path) -> PathBuf {
        let path = absolute(path);
        if !system::is_blind() {
            return path;
        }
        let (Some(directory), Some(name)) = (path.parent(), path.file_name().and_then(OsStr::to_str)) else {
            return path;
        };
        let directory = real_directory(directory);
        match self.with_names(&directory, |names| real_name(names, &directory, name)) {
            Some(name) => directory.join(name),
            None if system::is_file(&path) => directory.join(name),
            None => with_large_drive(&path),
        }
    }

    /// The file that a path means, which may lack an ending and a `_`.
    pub fn find(&self, path: &Path, import: bool) -> Found {
        let named = matches!(path.extension().and_then(OsStr::to_str), Some("sass" | "scss" | "css"));
        if named {
            let stem = path.with_extension("");
            let end = &path.to_string_lossy()[stem.as_os_str().len()..];
            let special = if import { self.one(self.with_partial(with(&stem, &[".import", end])))? } else { None };
            return match special {
                Some(found) => Ok(Some(found)),
                None => self.one(self.with_partial(path.to_owned())),
            };
        }
        match self.without_ending(path, import)? {
            None if system::is_dir(path) => self.without_ending(&path.join("index"), import),
            found => Ok(found),
        }
    }

    fn without_ending(&self, path: &Path, import: bool) -> Found {
        let ends = |path: &Path| {
            let all = |ends: &[&str]| ends.iter().flat_map(|end| self.with_partial(with(path, &[end]))).collect();
            let found: Vec<_> = all(&[".sass", ".scss"]);
            self.one(if found.is_empty() { all(&[".css"]) } else { found })
        };
        match if import { ends(&with(path, &[".import"]))? } else { None } {
            Some(found) => Ok(Some(found)),
            None => ends(path),
        }
    }

    /// Those that exist of a file and its partial.
    fn with_partial(&self, path: PathBuf) -> Vec<PathBuf> {
        let Some(name) = path.file_name() else { return Vec::new() };
        let mut partial = std::ffi::OsString::from("_");
        partial.push(name);
        [path.with_file_name(partial), path].into_iter().filter(|path| self.is_file(path)).collect()
    }

    fn one(&self, mut found: Vec<PathBuf>) -> Found {
        if found.len() > 1 {
            let all: String = found.iter().map(|path| format!("\n  {}", shown(path))).collect();
            return Err(format!("It's not clear which file to import. Found:{all}"));
        }
        Ok(found.pop())
    }
}

/// `C:\a` for `c:\a`, and in WebAssembly `/C:/a` for `/c:/a`.
fn with_large_drive(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.find(':') {
        Some(at) if at < 3 && system::is_windows() => (text[..at].to_ascii_uppercase() + &text[at..]).into(),
        _ => path.to_owned(),
    }
}

fn with(path: &Path, more: &[&str]) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    more.iter().for_each(|more| path.push(more));
    path.into()
}

/// The scheme of a URL, if it has one.
pub fn scheme(url: &str) -> Option<&str> {
    let end = url.find([':', '/', '?', '#'])?;
    url[end..].starts_with(':').then(|| &url[..end])
}

/// The path that a `file:` URL or a relative one names.
pub fn path_of(url: &str) -> PathBuf {
    let path = &url[..url.find(['?', '#']).unwrap_or(url.len())];
    let (host, path) = match path.strip_prefix("file:") {
        Some(rest) => {
            rest.strip_prefix("//").map_or(("", rest), |rest| rest.split_at(rest.find('/').unwrap_or(rest.len())))
        }
        None => ("", path),
    };
    let path = decode(path);
    if !cfg!(windows) {
        return path.into();
    }
    // `/C:/a` is on a drive, and `//host/a` on another computer.
    let drive = path.as_bytes().get(2) == Some(&b':') && path.starts_with('/');
    let path = if drive { &path[1..] } else { &path };
    if host.is_empty() { path.replace('/', "\\") } else { format!("\\\\{host}{}", path.replace('/', "\\")) }.into()
}

/// The URL of a file with an absolute path.
pub fn url_of(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.into_owned() };
    let start = match path.strip_prefix("//") {
        Some(_) if cfg!(windows) => "file:",
        _ if path.starts_with('/') => "file://",
        _ => "file:///",
    };
    let mut url = start.to_owned();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// Puts the bytes in that `%41` and the like stand for.
pub fn decode(text: &str) -> String {
    let digit = |at: usize| (*text.as_bytes().get(at)? as char).to_digit(16);
    let (mut out, mut at) = (Vec::with_capacity(text.len()), 0);
    while let Some(&byte) = text.as_bytes().get(at) {
        match (byte, digit(at + 1), digit(at + 2)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                at += 3;
            }
            _ => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

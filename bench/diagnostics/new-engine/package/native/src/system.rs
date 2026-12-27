//! What this package needs from the disk and doesn't know in WebAssembly, where
//! lib/disk.cjs answers.

/// The names in a directory, and whether each is a file. None for a link or something
/// else that has to be looked at.
pub type Entries = Vec<(String, Option<bool>)>;

#[cfg(target_arch = "wasm32")]
pub use crate::wasm::{directory, entries, is_blind, is_dir, is_file, is_windows, long_name, read, written};

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::Entries;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    pub fn is_windows() -> bool {
        cfg!(windows)
    }

    /// Whether names that differ in upper and lower case mean the same file.
    pub fn is_blind() -> bool {
        cfg!(any(windows, target_os = "macos"))
    }

    /// None if the system doesn't say.
    pub fn entries(directory: &Path) -> Option<Entries> {
        let entries = match std::fs::read_dir(directory) {
            Err(e) if e.kind() != ErrorKind::NotFound => return None,
            entries => entries,
        };
        let entry = |entry: std::fs::DirEntry| {
            let kind = entry.file_type().ok().filter(|kind| kind.is_file() || kind.is_dir());
            Some((entry.file_name().into_string().ok()?, kind.map(|kind| kind.is_file())))
        };
        Some(entries.into_iter().flatten().flatten().filter_map(entry).collect())
    }

    pub fn is_file(path: &Path) -> bool {
        path.is_file()
    }

    pub fn is_dir(path: &Path) -> bool {
        path.is_dir()
    }

    /// The name of a file that Windows also has a short one for.
    pub fn long_name(path: &Path) -> Option<String> {
        let path = if is_windows() { std::fs::canonicalize(path).ok()? } else { return None };
        path.file_name()?.to_str().map(str::to_owned)
    }

    pub fn directory() -> PathBuf {
        std::env::current_dir().unwrap_or_default()
    }

    /// A path as people read it.
    pub fn written(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    /// What an error of the system says in Node.js, and so in Dart Sass. Windows has
    /// words of its own for it.
    fn describe(e: &std::io::Error) -> String {
        match e.raw_os_error() {
            Some(2 | 3 | 123) if is_windows() => "no such file or directory".to_owned(),
            Some(5) if is_windows() => "operation not permitted".to_owned(),
            Some(32 | 33) if is_windows() => "resource busy or locked".to_owned(),
            _ => {
                let text = e.to_string();
                let text = text.split(" (os error").next().unwrap_or_default();
                text.chars().take(1).flat_map(char::to_lowercase).chain(text.chars().skip(1)).collect()
            }
        }
    }

    /// The text of a file, with a character of its own for what is not UTF-8.
    pub fn read(path: &Path) -> Result<String, String> {
        let text = std::fs::read(path).map_err(|e| describe(&e))?;
        Ok(String::from_utf8(text).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }
}

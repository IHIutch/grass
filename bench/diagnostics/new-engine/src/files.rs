//! The source files of a compile, already in memory.

use crate::values::{hash_bytes, mix};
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

    /// Whether any file is only for `@import`.
    pub(crate) fn import_only(&self) -> bool {
        self.import_only
    }
}

//! Record the first compile's filesystem observations, including negative
//! lookups. A list of loaded files alone misses new, higher-priority imports.

use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use grass_compiler::{DirListing, EntryKind, Fs, StdFs};

use super::DepWatcher;

type Entries = HashMap<OsString, EntryKind>;

fn kind(ty: fs::FileType) -> EntryKind {
    if ty.is_file() {
        EntryKind::File
    } else if ty.is_dir() {
        EntryKind::Dir
    } else {
        EntryKind::Other
    }
}

// Follow symlinks for direct probes, just like Path::is_file / is_dir.
// Only a definite miss can be replayed as a negative lookup.
fn probe(path: &Path) -> io::Result<Option<EntryKind>> {
    match path.metadata() {
        Ok(meta) => Ok(Some(kind(meta.file_type()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Read the names and kinds once. The compiler and the snapshot must see
/// the very same listing, even if an editor is saving files concurrently.
fn entries(dir: &Path) -> io::Result<Option<Entries>> {
    let iter = match fs::read_dir(dir) {
        Ok(iter) => iter,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut names = Entries::new();
    for entry in iter {
        let entry = entry?;
        names.insert(entry.file_name(), kind(entry.file_type()?));
    }
    Ok(Some(names))
}

#[derive(Debug, Default)]
struct Snapshot {
    // Keep exact bytes, not mtimes: atomic replacements can preserve both
    // timestamps and length. A symlink can change targets even with equal bytes.
    reads: Vec<(PathBuf, PathBuf, Vec<u8>)>,
    listings: Vec<(PathBuf, Option<Entries>)>,
    // Direct probes cover ambiguous listings (e.g. symlinks) and explicit CSS.
    probes: Vec<(PathBuf, Option<EntryKind>)>,
}

impl Snapshot {
    fn unchanged(self, watches: &DepWatcher) -> bool {
        let covered = |dir: &Path| watches.covers_directory(dir);
        // A load path may have won only because a higher-priority lookup
        // missed. A matching listing is insufficient if the watcher cannot
        // see a new candidate after we recheck that directory.
        !self.reads.is_empty()
            && self.listings.into_iter().all(|(dir, before)| {
                covered(&dir) && entries(&dir).is_ok_and(|after| after == before)
            })
            && self.probes.into_iter().all(|(path, before)| {
                // A probe follows symlinks. Its parent alone cannot cover
                // the target of a link, including a dangling one.
                path.parent().is_some_and(covered)
                    && match path.symlink_metadata() {
                        Ok(meta) => !meta.is_symlink() && Some(kind(meta.file_type())) == before,
                        Err(e) => e.kind() == io::ErrorKind::NotFound && before.is_none(),
                    }
            })
            && self.reads.into_iter().all(|(path, target, bytes)| {
                // A chain of links may have an unwatched intermediate
                // hop even if both endpoint directories are registered.
                path.parent().is_some_and(covered)
                    && (path == target || path.symlink_metadata().is_ok_and(|meta| meta.is_file()))
                    && fs::canonicalize(&path).is_ok_and(|now| now == target)
                    && fs::read(path).is_ok_and(|now| now == bytes)
            })
    }
}

/// Outside the initial compile, use the local filesystem without recording.
/// Taking the snapshot drops all source bytes before any follow-up compile.
#[derive(Debug, Default)]
pub(crate) struct StartupFs(RefCell<Option<Snapshot>>);

impl StartupFs {
    pub(super) fn start(&self) {
        self.0.replace(Some(Snapshot::default()));
    }

    fn probe_kind(&self, path: &Path) -> Option<EntryKind> {
        let mut active = self.0.borrow_mut();
        match probe(path) {
            Ok(found) => {
                if let Some(snapshot) = active.as_mut() {
                    snapshot.probes.push((path.to_owned(), found));
                }
                found
            }
            Err(_) => {
                *active = None;
                None
            }
        }
    }

    pub(super) fn unchanged_after_registration(
        &self,
        loaded: Option<&[PathBuf]>,
        watches: &DepWatcher,
    ) -> bool {
        let snapshot = self.0.take();
        // Local canonicalization can also touch the disk directly. Verify
        // the compiler's on-disk spellings, including the entry, afresh.
        loaded.is_some_and(|paths| {
            !paths.is_empty()
                && paths
                    .iter()
                    .all(|path| StdFs.canonicalize(path).is_ok_and(|now| now == *path))
        }) && snapshot.is_some_and(|snapshot| snapshot.unchanged(watches))
    }
}

impl Fs for StartupFs {
    fn is_local_filesystem(&self) -> bool {
        true
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        StdFs.canonicalize(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.probe_kind(path) == Some(EntryKind::File)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.probe_kind(path) == Some(EntryKind::Dir)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let bytes = StdFs.read(path)?;
        let mut active = self.0.borrow_mut();
        if let Some(snapshot) = active.as_mut() {
            match fs::canonicalize(path) {
                Ok(target) => snapshot
                    .reads
                    .push((path.to_owned(), target, bytes.clone())),
                Err(_) => *active = None,
            }
        }
        Ok(bytes)
    }

    fn dir_listing(&self, dir: &Path) -> Option<DirListing> {
        let mut active = self.0.borrow_mut();
        let Some(snapshot) = active.as_mut() else {
            return StdFs.dir_listing(dir);
        };
        let Ok(names) = entries(dir) else {
            // An incomplete listing can't establish absence.
            *active = None;
            return StdFs.dir_listing(dir);
        };
        let listing = names.as_ref().map(|names| {
            let mut listing = DirListing::default();
            for (name, kind) in names {
                listing.insert(name.clone(), *kind);
            }
            listing
        });
        snapshot.listings.push((dir.to_owned(), names));
        listing
    }
}

use std::{
    borrow::Cow,
    cell::RefCell,
    ffi::OsStr,
    ffi::OsString,
    io::{self, Error, ErrorKind},
    path::{Component, Path, PathBuf},
    rc::Rc,
};

use rustc_hash::{FxHashMap, FxHashSet};

/// A directory listing snapshot used to batch multiple existence probes
/// (that would otherwise each be a separate `stat`/`getattrlist` call) into a
/// single directory read.
///
/// To avoid changing case-sensitivity or symlink-following semantics versus a
/// direct `is_file`/`is_dir` check, this only ever proves two things without
/// re-touching the filesystem:
/// - a name is DEFINITELY a plain (non-symlink) file/dir, because it was seen
///   as one, byte-exact, in the listing; or
/// - an ASCII name is DEFINITELY absent, because no case-insensitive variant
///   of it appears anywhere in the listing at all. (A non-ASCII name's
///   absence is never proven: filesystems may fold its case or Unicode
///   normalization in ways a lowercase comparison doesn't model.)
///
/// Anything else (a same-named symlink, a case-only variant match, or a
/// file/dir mismatch) is ambiguous and callers must fall back to a direct
/// filesystem check — exactly preserving today's behavior for those rarer
/// cases.
#[derive(Debug, Default)]
pub struct DirListing {
    plain_files: FxHashSet<OsString>,
    plain_dirs: FxHashSet<OsString>,
    /// Every entry name (files, dirs, symlinks, other), bucketed by its
    /// lowercase form. The bucket keeps the on-disk spellings so
    /// canonicalization can recover a component's real case.
    names_by_lower: FxHashMap<String, NameBucket>,
    /// Whether any entry name is non-ASCII. On a case-insensitive
    /// filesystem such a name may fold to an ASCII request (`straße` opens
    /// as `strasse`), so no ASCII miss here is provable.
    has_non_ascii: bool,
}

/// The on-disk spellings of the entries that share one lowercase form. More
/// than one only happens on a case-sensitive filesystem.
#[derive(Debug)]
enum NameBucket {
    One(OsString),
    Many(Vec<OsString>),
}

impl NameBucket {
    fn as_slice(&self) -> &[OsString] {
        match self {
            NameBucket::One(name) => std::slice::from_ref(name),
            NameBucket::Many(names) => names,
        }
    }
}

/// The kind of a directory entry, abstracted away from `std::fs::FileType` so
/// non-native `Fs` implementations (e.g. a JS-backed bridge on wasm) can
/// build a [`DirListing`] from their own directory-listing primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// Symlinks and anything else that couldn't be classified.
    Other,
}

impl DirListing {
    /// Records one directory entry. See [`EntryKind::Other`] for what's
    /// deliberately excluded from `plain_files`/`plain_dirs`.
    pub fn insert(&mut self, name: OsString, kind: EntryKind) {
        self.has_non_ascii |= !name.as_encoded_bytes().is_ascii();
        match kind {
            EntryKind::File => {
                self.plain_files.insert(name.clone());
            }
            EntryKind::Dir => {
                self.plain_dirs.insert(name.clone());
            }
            // symlinks (and anything we couldn't stat) are deliberately left
            // out of plain_files/plain_dirs so lookups for them fall back to
            // a direct filesystem check.
            EntryKind::Other => {}
        }
        let lower = name.to_string_lossy().to_lowercase();
        match self.names_by_lower.entry(lower) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(NameBucket::One(name));
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                let bucket = slot.get_mut();
                match bucket {
                    NameBucket::One(first) => {
                        let first = std::mem::take(first);
                        *bucket = NameBucket::Many(vec![first, name]);
                    }
                    NameBucket::Many(names) => names.push(name),
                }
            }
        }
    }

    /// Whether `name` may name a listed entry. Absence is only provable
    /// when the request and (on case-insensitive platforms) every listed
    /// name are ASCII: such a filesystem may also fold non-ASCII case or
    /// Unicode normalization (`e` plus a combining accent opens an on-disk
    /// `é`; `strasse` opens `straße`), which a lowercase comparison doesn't
    /// model.
    fn may_contain(&self, name: &OsStr) -> bool {
        !name.as_encoded_bytes().is_ascii()
            || (CASE_INSENSITIVE_PLATFORM && self.has_non_ascii)
            || self
                .names_by_lower
                .contains_key(&name.to_string_lossy().to_lowercase())
    }

    /// The on-disk spelling of the entry `name` refers to, or `None` if no
    /// such entry is listed.
    ///
    /// An exact match always wins. With `case_insensitive`, a name that
    /// differs only in ASCII letter case resolves to the single listed entry
    /// it matches, like dart-sass's `_realCasePath`. Several case variants
    /// can only coexist on a case-sensitive filesystem, where an inexact name
    /// names nothing, so that case also returns `None`.
    fn real_name(&self, name: &OsStr, case_insensitive: bool) -> Option<&OsStr> {
        let bucket = self
            .names_by_lower
            .get(&name.to_string_lossy().to_lowercase())?
            .as_slice();
        if let Some(exact) = bucket.iter().find(|entry| entry.as_os_str() == name) {
            return Some(exact);
        }
        if !case_insensitive {
            return None;
        }
        let name = name.to_str()?;
        let mut matches = bucket.iter().filter(|entry| {
            entry
                .to_str()
                .is_some_and(|entry| entry.eq_ignore_ascii_case(name))
        });
        let only = matches.next()?;
        matches.next().is_none().then_some(only.as_os_str())
    }

    /// `Some(true/false)` if provable from the listing alone; `None` if the
    /// caller must fall back to a direct `is_file` check.
    pub fn probe_is_file(&self, name: &OsStr) -> Option<bool> {
        if self.plain_files.contains(name) {
            return Some(true);
        }
        if !self.may_contain(name) {
            return Some(false);
        }
        None
    }

    /// `Some(true/false)` if provable from the listing alone; `None` if the
    /// caller must fall back to a direct `is_dir` check.
    pub fn probe_is_dir(&self, name: &OsStr) -> Option<bool> {
        if self.plain_dirs.contains(name) {
            return Some(true);
        }
        if !self.may_contain(name) {
            return Some(false);
        }
        None
    }
}

/// A trait to allow replacing the file system lookup mechanisms.
///
/// As it stands, this is imperfect: it’s still using the types and some operations from
/// `std::path`, which constrain it to the target platform’s norms. This could be ameliorated by
/// the use of associated types for `Path` and `PathBuf`, and putting all remaining methods on this
/// trait (`is_absolute`, `parent`, `join`, *&c.*); but that would infect too many other APIs to be
/// desirable, so we live with it as it is—which is also acceptable, because the motivating example
/// use case is mostly using this as an optimisation over the real platform underneath.
pub trait Fs: std::fmt::Debug {
    /// Returns `true` if the path exists on disk and is pointing at a directory.
    fn is_dir(&self, path: &Path) -> bool;
    /// Returns `true` if the path exists on disk and is pointing at a regular file.
    fn is_file(&self, path: &Path) -> bool;
    /// Read the entire contents of a file into a bytes vector.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Canonicalize a file path
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }

    /// Returns `true` if this implementation reads the local filesystem
    /// exactly as [`std::fs`] does, and its [`canonicalize`](Fs::canonicalize)
    /// is the dart-sass-compatible algorithm [`StdFs`] uses.
    ///
    /// When it is, the compiler canonicalizes paths itself, reusing its
    /// per-compile cache of [`dir_listing`](Fs::dir_listing) results (and
    /// calling [`std::fs`] directly) instead of calling `canonicalize` for
    /// every loaded file. The default is `false`, which always calls
    /// `canonicalize`.
    fn is_local_filesystem(&self) -> bool {
        false
    }

    /// Given a list of candidate file paths, return the first one that exists.
    /// This allows batch resolution in a single call, reducing overhead for
    /// implementations that cross a boundary (e.g. WASM-JS).
    ///
    /// The default implementation falls back to per-path `is_file()` checks.
    fn resolve_first_existing(&self, candidates: &[PathBuf]) -> Option<PathBuf> {
        candidates.iter().find(|p| self.is_file(p)).cloned()
    }

    /// Returns a snapshot of `dir`'s entries, used to batch many
    /// existence-probing candidates that share the same parent directory
    /// into a single directory read instead of one filesystem call per
    /// candidate.
    ///
    /// Returns `None` if the directory can't be listed (doesn't exist, IO
    /// error) or if this implementation doesn't support batched listing —
    /// callers must fall back to per-candidate `is_file`/`is_dir` checks in
    /// that case, so this is purely an optional optimization.
    fn dir_listing(&self, _dir: &Path) -> Option<DirListing> {
        None
    }
}

/// Use [`std::fs`] to read any files from disk.
///
/// This is the default file system implementation.
#[derive(Debug)]
pub struct StdFs;

impl Fs for StdFs {
    #[inline]
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    #[inline]
    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    #[inline]
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    /// Canonicalizes `path` the way dart-sass does: make it absolute and
    /// remove `.` and `..` lexically, without resolving symlinks. On macOS
    /// and Windows, also correct each component's letter case to its
    /// on-disk spelling. Returns a `NotFound` error if `path` doesn't exist.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        FsCache::default()
            .canonicalize_local(self, path)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "path does not exist"))
    }

    fn is_local_filesystem(&self) -> bool {
        true
    }

    fn dir_listing(&self, dir: &Path) -> Option<DirListing> {
        let entries = std::fs::read_dir(dir).ok()?;
        let mut listing = DirListing::default();
        for entry in entries.flatten() {
            let kind = match entry.file_type() {
                Ok(ft) if ft.is_file() => EntryKind::File,
                Ok(ft) if ft.is_dir() => EntryKind::Dir,
                _ => EntryKind::Other,
            };
            listing.insert(entry.file_name(), kind);
        }
        Some(listing)
    }
}

/// A file system implementation that acts like it’s completely empty.
///
/// This may be useful for security as it denies all access to the file system (so `@import` is
/// prevented from leaking anything); you’ll need to use [`from_string`][crate::from_string] for
/// this to make any sense (since [`from_path`][crate::from_path] would fail to find a file).
#[derive(Debug)]
pub struct NullFs;

impl Fs for NullFs {
    #[inline]
    fn is_file(&self, _path: &Path) -> bool {
        false
    }

    #[inline]
    fn is_dir(&self, _path: &Path) -> bool {
        false
    }

    #[inline]
    fn read(&self, _path: &Path) -> io::Result<Vec<u8>> {
        Err(Error::new(
            ErrorKind::NotFound,
            "NullFs, there is no file system",
        ))
    }
}

/// Whether this platform's filesystems are usually case-insensitive. Here,
/// like dart-sass, canonicalization replaces each path component with its
/// on-disk spelling, so `A.scss` and `a.scss` are one module.
const CASE_INSENSITIVE_PLATFORM: bool = cfg!(any(target_os = "macos", windows));

/// Per-compile filesystem caches shared by import resolution and
/// canonicalization. Keyed by the path's raw `OsStr` bytes: hashing a `Path`
/// walks its components, and byte-identical keys are all these caches need.
#[derive(Debug, Default)]
pub(crate) struct FsCache {
    /// Canonical forms, keyed by the path that was asked for. Ancestor
    /// directories are memoized too, so each directory is resolved once.
    canonical: FxHashMap<OsString, PathBuf>,
    /// Directory listings, used to batch existence probes for many import
    /// candidates in one directory into a single read. `RefCell` lets the
    /// `&self` candidate-resolution helpers fill it. `None` means the
    /// directory couldn't be listed, or the `Fs` doesn't support listing.
    listings: RefCell<FxHashMap<OsString, Option<Rc<DirListing>>>>,
}

impl FsCache {
    pub(crate) fn dir_listing(&self, fs: &dyn Fs, dir: &Path) -> Option<Rc<DirListing>> {
        if let Some(cached) = self.listings.borrow().get(dir.as_os_str()) {
            return cached.clone();
        }
        let listing = fs.dir_listing(dir).map(Rc::new);
        self.listings
            .borrow_mut()
            .insert(dir.as_os_str().to_os_string(), listing.clone());
        listing
    }

    fn has_listing(&self, dir: &Path) -> bool {
        self.listings.borrow().contains_key(dir.as_os_str())
    }

    /// `fs.canonicalize(path)`, or `path` itself if that fails. Memoized for
    /// the life of the cache.
    pub(crate) fn canonicalize(&mut self, fs: &dyn Fs, path: &Path) -> PathBuf {
        if let Some(cached) = self.canonical.get(path.as_os_str()) {
            return cached.clone();
        }
        let result = if fs.is_local_filesystem() {
            let absolute = absolute_normalized(path);
            match self.real_path(fs, &absolute) {
                // `real_path` already memoized it under this very key (the
                // cache compares raw bytes, unlike `Path`'s `==`).
                Some(real) if absolute.as_os_str() == path.as_os_str() => return real,
                Some(real) => real,
                None => path.to_path_buf(),
            }
        } else {
            fs.canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        };
        self.canonical
            .insert(path.as_os_str().to_os_string(), result.clone());
        result
    }

    /// dart-sass's `canonicalize` (`lib/src/io.dart`): `absolute` plus
    /// lexical `normalize`, then on macOS and Windows `_realCasePath`, which
    /// fixes each component's case but never follows a symlink. Two
    /// symlinked paths to one file are therefore two modules, as in
    /// dart-sass.
    ///
    /// Returns `None` if `path` doesn't exist. `fs` must read the local
    /// filesystem ([`Fs::is_local_filesystem`]). Only the absolute form's
    /// result is memoized here; [`FsCache::canonicalize`] owns the entry for
    /// `path` itself.
    fn canonicalize_local(&mut self, fs: &dyn Fs, path: &Path) -> Option<PathBuf> {
        self.real_path(fs, &absolute_normalized(path))
    }

    /// The on-disk spelling of absolute, normalized `path`, or `None` if it
    /// doesn't exist. Results are memoized.
    ///
    /// The last component is looked up in its parent's listing when import
    /// resolution has already read it. Otherwise one `realpath` settles the
    /// common case: if it returns `path` unchanged, no component is a
    /// symlink or differs in case, so `path` is canonical. Only a mismatch
    /// falls back to listing the parent and recursing.
    fn real_path(&mut self, fs: &dyn Fs, path: &Path) -> Option<PathBuf> {
        if let Some(cached) = self.canonical.get(path.as_os_str()) {
            return Some(cached.clone());
        }
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            // The root (or a bare prefix) is its own canonical form.
            return Some(path.to_path_buf());
        };

        if !self.has_listing(parent) {
            if !CASE_INSENSITIVE_PLATFORM {
                // Only existence matters: ancestors are already lexical.
                if !(fs.is_file(path) || fs.is_dir(path)) {
                    return None;
                }
                self.canonical
                    .insert(path.as_os_str().to_os_string(), path.to_path_buf());
                return Some(path.to_path_buf());
            }
            if std::fs::canonicalize(path).is_ok_and(|real| without_verbatim_prefix(real) == path) {
                self.canonical
                    .insert(path.as_os_str().to_os_string(), path.to_path_buf());
                return Some(path.to_path_buf());
            }
        }

        let real_parent = if CASE_INSENSITIVE_PLATFORM {
            Cow::Owned(self.real_path(fs, parent)?)
        } else {
            Cow::Borrowed(parent)
        };
        let listed = self.dir_listing(fs, &real_parent).map(|entries| {
            entries
                .real_name(name, CASE_INSENSITIVE_PLATFORM)
                .map(OsStr::to_os_string)
        });
        let real_name = match listed {
            Some(Some(real_name)) => real_name,
            Some(None) if !CASE_INSENSITIVE_PLATFORM => return None,
            // No ASCII case match in the listing, or no listing at all.
            _ => on_disk_name(fs, &real_parent.join(name))?,
        };
        let result = real_parent.join(real_name);
        self.canonical
            .insert(path.as_os_str().to_os_string(), result.clone());
        Some(result)
    }
}

/// The on-disk name of `path`'s last component when a directory listing
/// couldn't supply it, or `None` if `path` doesn't exist.
///
/// Like dart-sass's `_realCasePath`: an ordinary entry takes the basename
/// `realpath` reports, which covers case variants beyond ASCII and Unicode
/// normalization differences; a symlink keeps the spelling it was given.
/// On case-sensitive platforms only existence is checked.
fn on_disk_name(fs: &dyn Fs, path: &Path) -> Option<OsString> {
    let name = path.file_name()?.to_os_string();
    if !CASE_INSENSITIVE_PLATFORM {
        return (fs.is_file(path) || fs.is_dir(path)).then_some(name);
    }
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() {
        return Some(name);
    }
    Some(
        std::fs::canonicalize(path)
            .ok()
            .and_then(|real| real.file_name().map(OsStr::to_os_string))
            .unwrap_or(name),
    )
}

/// Strips a Windows extended-length (`\\?\`) prefix, which
/// `std::fs::canonicalize` always adds, so the result compares equal to the
/// ordinary drive or UNC path it names. Elsewhere this is the identity.
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = s.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

/// `path` made absolute against the current directory, with `.` and `..`
/// removed lexically. On Windows the drive letter is uppercased, as dart-sass
/// does. If the current directory is unavailable, `path` is only normalized.
pub(crate) fn absolute_normalized(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        Cow::Borrowed(path)
    } else {
        std::path::absolute(path).map_or(Cow::Borrowed(path), Cow::Owned)
    };
    let normalized = normalize_path(&absolute);
    #[cfg(windows)]
    {
        if let Some(s) = normalized.to_str() {
            let bytes = s.as_bytes();
            if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_lowercase() {
                return PathBuf::from(format!("{}{}", s[..1].to_ascii_uppercase(), &s[1..]));
            }
        }
    }
    normalized
}

/// Normalize a path by resolving `.` and `..` components without touching
/// the filesystem (unlike `std::fs::canonicalize`).
pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                // Node on Windows passes drive-absolute paths as C:/...
                // to wasm32, whose Path sees C: as an ordinary component.
                // Clamp .. at that root just as Windows Path would.
                #[cfg(all(target_arch = "wasm32", feature = "wasm-exports"))]
                if matches!(
                    result.as_os_str().as_encoded_bytes(),
                    [drive, b':'] if drive.is_ascii_alphabetic()
                ) {
                    continue;
                }
                match result.components().next_back() {
                    // There's a real segment to cancel against — pop it.
                    Some(Component::Normal(_)) => {
                        result.pop();
                    }
                    // `..` above the root is a no-op; it stays clamped there
                    // rather than growing an invalid `/../..` path.
                    Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                    // Nothing to cancel against yet (empty result, or the
                    // last component is itself an unresolved `..`) — the
                    // `..` must accumulate, not silently vanish.
                    _ => result.push(component),
                }
            }
            Component::CurDir => {}
            _ => result.push(component),
        }
    }
    result
}

/// How to display an entry whose canonical form is `canonical`, the way
/// dart-sass does (its `prettyUri`): relative to the current directory when
/// `given` is relative, with `.`/`..` removed and each component's on-disk
/// case, and as `canonical` itself when `given` is absolute.
///
/// `given` is returned byte for byte when canonicalization didn't resolve
/// it (an importer URL like `my://entry.scss`, `stdin`, a missing file) or
/// nothing would change. A relative `given` keeps the `..` steps that climb
/// above the current directory; the rest lines up one-to-one with the end
/// of `canonical`, which is `given` made absolute and renamed per component.
pub(crate) fn entry_display_path(given: &Path, canonical: &Path) -> PathBuf {
    if !canonical.is_absolute() || canonical.as_os_str() == given.as_os_str() {
        return given.to_path_buf();
    }
    if given.is_absolute() {
        return canonical.to_path_buf();
    }
    let relative = normalize_path(given);
    let mut parts = relative.components().peekable();
    let mut display = PathBuf::new();
    while let Some(part @ Component::ParentDir) = parts.peek().copied() {
        display.push(part);
        parts.next();
    }
    let tail_len = parts.clone().count();
    if !parts.all(|part| matches!(part, Component::Normal(_))) {
        // A drive-relative Windows path (`C:in.scss`): keep it as given.
        return given.to_path_buf();
    }
    let canonical_tail: Vec<Component<'_>> = canonical.components().rev().take(tail_len).collect();
    if canonical_tail.len() != tail_len {
        return given.to_path_buf();
    }
    display.extend(canonical_tail.into_iter().rev());
    if display.as_os_str() == given.as_os_str() {
        return given.to_path_buf();
    }
    display
}

#[cfg(test)]
mod entry_display_path_tests {
    use std::{
        ffi::OsStr,
        path::{Path, PathBuf},
    };

    use super::entry_display_path;

    /// A filesystem root: `/proj` has no drive on Windows, so it isn't
    /// absolute there.
    #[cfg(windows)]
    const ROOT: &str = "C:\\";
    #[cfg(not(windows))]
    const ROOT: &str = "/";

    // Results are compared as `Path`s (component-wise, so separator
    // spelling is moot) except where the exact spelling is the point.
    fn abs(path: &str) -> PathBuf {
        Path::new(ROOT).join(path)
    }

    #[test]
    fn unresolved_path_is_returned_byte_for_byte() {
        // An importer URL with no file behind it canonicalizes to itself;
        // rebuilding it from components would collapse `//`.
        for given in ["my://entry.scss", "stdin"] {
            let given = Path::new(given);
            assert_eq!(
                entry_display_path(given, given).as_os_str(),
                given.as_os_str()
            );
        }
    }

    #[test]
    fn relative_entry_takes_on_disk_case_and_stays_relative() {
        assert_eq!(
            entry_display_path(Path::new("IN.SCSS"), &abs("proj/in.scss")),
            Path::new("in.scss")
        );
        assert_eq!(
            entry_display_path(Path::new("Sub/IN.SCSS"), &abs("proj/sub/in.scss")),
            Path::new("sub/in.scss")
        );
    }

    #[test]
    fn dot_dot_is_removed_and_surviving_components_take_on_disk_case() {
        assert_eq!(
            entry_display_path(
                Path::new("ACTUAL/CHILD/../IN.SCSS"),
                &abs("proj/actual/in.scss")
            ),
            Path::new("actual/in.scss")
        );
        assert_eq!(
            entry_display_path(Path::new("./in.scss"), &abs("proj/in.scss")),
            Path::new("in.scss")
        );
    }

    #[test]
    fn leading_dot_dot_above_the_current_directory_is_kept() {
        assert_eq!(
            entry_display_path(Path::new("../Other/IN.SCSS"), &abs("other/in.scss")),
            Path::new("../other/in.scss")
        );
    }

    #[test]
    fn absolute_entry_displays_as_canonical() {
        assert_eq!(
            entry_display_path(&abs("PROJ/IN.SCSS"), &abs("proj/in.scss")),
            abs("proj/in.scss")
        );
    }

    #[test]
    fn unchanged_relative_entry_keeps_its_spelling() {
        assert_eq!(
            entry_display_path(Path::new("in.scss"), &abs("proj/in.scss")).as_os_str(),
            OsStr::new("in.scss")
        );
    }
}

#[cfg(test)]
mod normalize_path_tests {
    use super::normalize_path;
    use std::path::Path;

    fn normalize(s: &str) -> String {
        normalize_path(Path::new(s)).to_str().unwrap().to_owned()
    }

    #[test]
    fn dot_and_dotdot_mixed() {
        assert_eq!(normalize("./a/./b"), "a/b");
    }

    #[test]
    fn dotdot_cancels_real_segment() {
        assert_eq!(normalize("a/b/../c"), "a/c");
    }

    #[test]
    fn trailing_dotdot_cancels_single_segment() {
        assert_eq!(normalize("a/.."), "");
    }

    #[test]
    fn leading_dotdot_accumulates_after_first_cancel() {
        // The first ".." cancels "a"; the second has nothing left to cancel
        // against and must accumulate rather than vanish.
        assert_eq!(normalize("a/../../b"), "../b");
    }

    #[test]
    fn bare_dotdot() {
        assert_eq!(normalize(".."), "..");
    }

    #[test]
    fn two_leading_dotdot_accumulate() {
        assert_eq!(normalize("../../a/b"), "../../a/b");
    }

    #[test]
    fn one_leading_dotdot_odd() {
        assert_eq!(normalize("../a"), "../a");
    }

    #[test]
    fn three_leading_dotdot_odd() {
        assert_eq!(normalize("../../../a"), "../../../a");
    }

    #[test]
    fn four_leading_dotdot_even() {
        assert_eq!(normalize("../../../../a"), "../../../../a");
    }

    #[test]
    fn absolute_path_dotdot_clamps_at_root() {
        // ".." above the filesystem root is a no-op, not an invalid "/.."
        assert_eq!(normalize("/../a"), "/a");
    }

    #[test]
    fn absolute_path_multiple_dotdot_clamp_at_root() {
        assert_eq!(normalize("/../../a/../b"), "/b");
    }
}

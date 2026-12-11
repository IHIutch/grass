//! `--watch`/`--poll`: recompiles a single INPUT->OUTPUT pair whenever a
//! `.scss`/`.sass` file changes, matching `npx sass@1.97.3 --watch`'s
//! message format and lifecycle (see the probe transcripts on solo todo
//! #227 and the tests in crates/lib/tests/cli.rs):
//!
//! - an initial compile, then a `Sass is watching for changes. Press Ctrl-C
//!   to stop.` banner (printed exactly once, after the first compile
//!   attempt, success or failure);
//! - each subsequent compile (triggered by a relevant file change) only
//!   prints its own `[timestamp] Compiled <input> to <output>.` line (or,
//!   on failure, the error -- already handled by `write_compile_result`,
//!   which also does the error-CSS overwrite/delete) and keeps watching;
//! - Ctrl-C (SIGINT) is left to the default OS disposition (exit 130,
//!   verified via npx) -- no signal handler is installed.
//!
//! ## Dependency tracking: per-loaded-file directories (todo #274)
//!
//! The compiler's dependency-only path lists every file the most recent
//! compile actually loaded via `@use`/`@forward`/`@import` -- including
//! `@use`d partials that contain only variables/mixins/functions and never
//! contribute an emitted CSS mapping. This is independent of source-map
//! generation, so watch mode doesn't pay for discarded serializer mappings or
//! VLQ encoding. When the user passes `--source-map`, watch retains the
//! existing source-map compile path and writes the same map output.
//!
//! After every compile (initial and every recompile), the watch set is
//! rebuilt from `loaded_files`: each loaded file's *parent directory* is
//! watched non-recursively (watching directories rather than individual
//! file paths survives editors' atomic-save patterns -- temp-file-then-
//! rename replaces the original inode, which a direct per-file watch can
//! miss). This is still directory-level, not a precise per-file diff --
//! an unrelated `.scss`/`.sass` file that happens to sit in the *same*
//! directory as a real dependency still triggers a recompile -- but it's
//! scoped to only the directories of files actually loaded, rather than the
//! entire entry-file directory tree.
//!
//! Every `-I`/`--load-path` directory stays watched recursively for the
//! whole session, as a fallback for files that might *start* mattering (e.g.
//! a new partial created to satisfy a currently-failing `@use`). And if a
//! compile fails (or, defensively, if `loaded_files` comes back empty --
//! `loaded_files` unavailable or partial), the entry file's own directory
//! falls back to a recursive watch until a compile succeeds again, so a
//! broken state still recovers regardless of which file the fix lands in.
//!
//! Changing the watch set can miss an edit that lands while it changes (the
//! poll watcher re-snapshots, FSEvents restarts its stream), so every
//! compile that changes a registration is followed by another compile. That
//! follow-up writes and announces only when its outcome differs (#58; see
//! `compile_and_watch`).
//!
//! Events are filtered to paths with a `.scss`/`.sass` extension before
//! triggering a recompile -- both to cut noise (editor swap files, the
//! `.css`/`.css.map` output this same process is writing into that same
//! directory) and, importantly, to avoid a self-feedback loop when OUTPUT
//! lives alongside INPUT (a very common layout): without the extension
//! filter, this process's own writes to the `.css`/`.css.map` files would
//! re-trigger themselves indefinitely.
//!
//! Timestamps are UTC (`[YYYY-MM-DD HH:MM]`), not dart's local wall-clock
//! time -- matching the host's local timezone would need a chrono/time-crate
//! dependency beyond the `notify` this feature was scoped to add.

use std::{
    collections::HashSet,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{channel, RecvTimeoutError},
    time::Duration,
};

use notify::{
    Config as NotifyConfig, Event, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode,
    Watcher,
};

use grass::{from_path_with_loaded_files, from_path_with_source_map, Options, SourceMapData};

use crate::{write_compile_result, WriteConfig};

pub(crate) struct WatchArgs<'a> {
    pub(crate) input: &'a str,
    pub(crate) output: &'a str,
    pub(crate) options: &'a Options<'a>,
    pub(crate) write_config: WriteConfig<'a>,
    pub(crate) load_paths: &'a [&'a std::path::Path],
    pub(crate) poll: bool,
}

type WatchCompileResult = (
    grass::Result<(String, Option<SourceMapData>)>,
    Option<Vec<PathBuf>>,
);

/// Tracks the directories currently watched for a single `--watch` session
/// and rebuilds that set after every compile from the compile's
/// `loaded_files` (see the module doc comment). `-I`/`--load-path`
/// directories are watched recursively for the whole session and never
/// change; everything else is adjusted incrementally so a long-running
/// session doesn't repeatedly watch/unwatch directories that didn't change
/// between compiles.
struct DepWatcher {
    watcher: Box<dyn Watcher>,
    entry_dir: Option<PathBuf>,
    load_path_roots: HashSet<PathBuf>,
    /// Non-recursively watched directories derived from the last compile's
    /// `loaded_files`, excluding anything already covered by
    /// `load_path_roots`.
    precise_dirs: HashSet<PathBuf>,
    /// Whether `entry_dir` currently has the failure-fallback recursive
    /// watch installed (see the module doc comment).
    fallback_active: bool,
}

impl DepWatcher {
    fn new(
        watcher: Box<dyn Watcher>,
        entry_dir: Option<PathBuf>,
        load_paths: &[&Path],
        cwd: &Path,
    ) -> io::Result<Self> {
        let mut this = Self {
            watcher,
            // Physical, like every other registration (see `update`).
            entry_dir: entry_dir.map(|dir| physical_dir(&dir)),
            load_path_roots: HashSet::new(),
            precise_dirs: HashSet::new(),
            fallback_active: false,
        };

        for load_path in load_paths {
            this.load_path_roots
                .insert(physical_dir(&crate::absolute_source_path(
                    &load_path.to_string_lossy(),
                    cwd,
                )));
        }
        for root in &this.load_path_roots {
            this.watcher
                .watch(root, RecursiveMode::Recursive)
                .map_err(notify_to_io_err)?;
        }

        // No compile has run yet, so there's no `loaded_files` to be
        // precise about -- start in fallback mode, matching the pre-#274
        // behavior for the very first compile. A load-path root that already
        // covers the entry directory recursively is coverage enough; a second
        // registration of the same physical directory would share its
        // OS-level watch, and dropping the fallback would then drop the root.
        if let Some(dir) = this.entry_dir.clone() {
            if !this.covered_by_root(&dir) {
                this.watcher
                    .watch(&dir, RecursiveMode::Recursive)
                    .map_err(notify_to_io_err)?;
                this.fallback_active = true;
            }
        }

        Ok(this)
    }

    /// Whether a recursive load-path root already watches `dir`.
    fn covered_by_root(&self, dir: &Path) -> bool {
        self.load_path_roots
            .iter()
            .any(|root| dir.starts_with(root))
    }

    /// `loaded_files` is `Some` (even if empty) exactly when the most recent
    /// compile succeeded and returned `SourceMapData`; `None` on a failed
    /// compile.
    ///
    /// Returns whether any registration changed. The caller then compiles
    /// again, because a change can miss an edit (see `compile_and_watch`).
    /// The result reports only changes that leave the watcher in a
    /// different state, so calling `update` again with the same files
    /// returns `false` and the caller's follow-up compiles terminate.
    fn update(&mut self, loaded_files: Option<Vec<PathBuf>>) -> bool {
        let Some(files) = loaded_files.filter(|f| !f.is_empty()) else {
            // Compile failed, or (defensively) reported no loaded files at
            // all -- neither should leave us with less coverage than we
            // already had, so keep whatever was watched before.
            if let Some(dir) = self.entry_dir.clone() {
                if !self.fallback_active
                    && !self.covered_by_root(&dir)
                    && self.watcher.watch(&dir, RecursiveMode::Recursive).is_ok()
                {
                    self.fallback_active = true;
                    return true;
                }
            }
            return false;
        };

        // Drop the failure-fallback watch on `entry_dir` *before* applying
        // the precise diff below -- `entry_dir` is very likely also one of
        // `dirs` (the entry file itself is always in `loaded_files`), and
        // re-watching a path non-recursively while it's still registered
        // recursively, then unwatching, would cancel the new watch instead
        // of the stale recursive one (`notify` keys a path's watch by path,
        // not by registration order).
        //
        // Removing the fallback can also take down registrations it merely
        // overlapped: it replaced a precise registration of `entry_dir`
        // itself (same key), and inotify tears down every directory the
        // recursive walk reached -- including directories *outside*
        // `entry_dir` reached through a symlink, whose single per-directory
        // watch a load-path root or a precise directory shares. Which ones
        // survived depends on the backend, so re-register them all: clear
        // every root before restoring any (roots can overlap each other),
        // and forget every precise directory so the diff below reinstalls
        // the ones still needed. This runs only after the first compile and
        // after recovering from a failure.
        let mut changed = false;
        if self.fallback_active {
            if let Some(dir) = &self.entry_dir {
                let _ = self.watcher.unwatch(dir);
            }
            for dir in self.precise_dirs.drain() {
                let _ = self.watcher.unwatch(&dir);
            }
            for root in &self.load_path_roots {
                let _ = self.watcher.unwatch(root);
            }
            for root in &self.load_path_roots {
                let _ = self.watcher.watch(root, RecursiveMode::Recursive);
            }
            self.fallback_active = false;
            changed = true;
        }

        // Loaded files keep their symlinked spelling (dart-sass never
        // resolves symlinks), so a file symlink's directory sees no event
        // when its target is edited elsewhere: watch the target's directory
        // too. Every registration is keyed by its physical directory. Two
        // spellings of one directory (an alias and its real path) would
        // otherwise share one OS-level watch, and unwatching the stale
        // spelling would silently drop the one still in use.
        let dirs: HashSet<PathBuf> = files
            .iter()
            .flat_map(|f| {
                let link_dir = f.parent().map(physical_dir);
                let target_dir = std::fs::canonicalize(f)
                    .ok()
                    .and_then(|real| real.parent().map(Path::to_path_buf));
                link_dir.into_iter().chain(target_dir)
            })
            .filter(|d| !self.covered_by_root(d))
            .collect();

        for dir in self.precise_dirs.difference(&dirs) {
            let _ = self.watcher.unwatch(dir);
            changed = true;
        }
        for dir in dirs.difference(&self.precise_dirs) {
            let _ = self.watcher.watch(dir, RecursiveMode::NonRecursive);
            changed = true;
        }
        self.precise_dirs = dirs;
        changed
    }
}

/// `dir` with every symlink resolved, or `dir` itself if it can't be.
fn physical_dir(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

pub(crate) fn run(args: WatchArgs) -> io::Result<()> {
    let (tx, rx) = channel::<notify::Result<Event>>();

    let watcher: Box<dyn Watcher> = if args.poll {
        Box::new(
            PollWatcher::new(
                move |res| {
                    let _ = tx.send(res);
                },
                NotifyConfig::default().with_poll_interval(Duration::from_millis(1000)),
            )
            .map_err(notify_to_io_err)?,
        )
    } else {
        Box::new(
            RecommendedWatcher::new(
                move |res| {
                    let _ = tx.send(res);
                },
                NotifyConfig::default(),
            )
            .map_err(notify_to_io_err)?,
        )
    };

    let cwd = std::env::current_dir().unwrap_or_default();
    let entry_dir = crate::absolute_source_path(args.input, &cwd)
        .parent()
        .map(Path::to_path_buf);

    let mut dep_watcher = DepWatcher::new(watcher, entry_dir, args.load_paths, &cwd)?;

    // The first compile can finish before the native watcher's stream has
    // started delivering events, so always compile once more after the
    // initial watch set settles. A failing first compile changes no
    // registration (the fallback is already in place), so it needs the
    // forced follow-up. Edits made before subscription are then reflected
    // before the readiness banner is emitted.
    compile_and_watch(&args, &mut dep_watcher, true)?;
    // Printed exactly once, right after the first compile attempt --
    // verified via npx sass@1.97.3 (present even when the initial compile
    // fails).
    println!("Sass is watching for changes. Press Ctrl-C to stop.");
    println!();
    io::stdout().flush()?;

    loop {
        let first = match rx.recv() {
            Ok(evt) => evt,
            // The watcher's sender was dropped (platform watcher thread
            // died) -- nothing left to watch.
            Err(_) => return Ok(()),
        };

        let mut changed = event_is_relevant(&first);
        // Coalesce a short burst of events from a single save (e.g. editors
        // that write a temp file then rename it over the target, which
        // shows up as separate Remove/Create events) into one recompile.
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(evt) => changed |= event_is_relevant(&evt),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }

        if !changed {
            continue;
        }

        compile_and_watch(&args, &mut dep_watcher, false)?;
    }
}

/// A Sass source file was plausibly modified/created/removed -- see the
/// module doc comment for why this filters on extension rather than a
/// precise dependency set, and why that filter also matters for avoiding a
/// self-feedback loop on this process's own output.
fn event_is_relevant(evt: &notify::Result<Event>) -> bool {
    let Ok(evt) = evt else {
        return false;
    };
    if !matches!(
        evt.kind,
        EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
    ) {
        return false;
    }
    evt.paths.iter().any(|p| {
        matches!(
            p.extension().and_then(|e| e.to_str()),
            Some("scss") | Some("sass")
        )
    })
}

/// Compile once for watch mode. Explicit source-map requests retain the
/// source-map result used by `write_compile_result`; ordinary watch compiles
/// use the dependency-only path so serializer mapping state stays disabled.
fn compile_for_watch(args: &WatchArgs) -> WatchCompileResult {
    if args.write_config.generate_source_map {
        let compile_result = from_path_with_source_map(args.input, args.options);
        let loaded_files = match &compile_result {
            Ok((_, Some(map))) => Some(map.loaded_files.clone()),
            Ok((_, None)) | Err(_) => None,
        };
        (compile_result, loaded_files)
    } else {
        let dependency_result = from_path_with_loaded_files(args.input, args.options);
        let loaded_files = match &dependency_result {
            Ok((_, files)) => Some(files.clone()),
            Err(_) => None,
        };
        let compile_result = dependency_result.map(|(css, _)| (css, None));
        (compile_result, loaded_files)
    }
}

/// Compiles, writes and announces the result, then rebuilds the watch set
/// from it.
///
/// Changing a registration can miss an edit that lands while it changes
/// (#58). notify's poll watcher snapshots a directory on `watch`, so an edit
/// made after this compile read a file but before the snapshot becomes the
/// baseline and never produces an event. FSEvents restarts its stream from
/// "now" on every `watch`/`unwatch`, which drops events from the gap. So
/// whenever `DepWatcher::update` changes a registration, compile again. That
/// compile reads every file after the new registrations are live, and the
/// watcher reports anything later.
///
/// A follow-up compile is written and announced only when its outcome
/// differs from the last one written. An ordinary error or recovery
/// therefore still prints once. `force_rescan` makes one follow-up even if
/// nothing changed (startup, see `run`). The follow-ups stop once a compile
/// leaves the registrations unchanged, which needs only a stable disk.
fn compile_and_watch(
    args: &WatchArgs,
    dep_watcher: &mut DepWatcher,
    mut force_rescan: bool,
) -> io::Result<()> {
    let embed_sources = args.write_config.embed_sources;
    let (compile_result, mut loaded_files) = compile_for_watch(args);
    let mut written = Outcome::of(&compile_result, embed_sources);
    write_and_announce(args, compile_result)?;

    loop {
        // `|`, not `||`: always consume the forced follow-up, so it adds a
        // compile only when nothing changed.
        if !(dep_watcher.update(loaded_files) | std::mem::take(&mut force_rescan)) {
            return Ok(());
        }
        let (compile_result, files) = compile_for_watch(args);
        let outcome = Outcome::of(&compile_result, embed_sources);
        if outcome != written {
            write_and_announce(args, compile_result)?;
            written = outcome;
        }
        loaded_files = files;
    }
}

/// What a compile wrote, for telling whether a follow-up compile in
/// `compile_and_watch` has anything new to write. The source map is rendered
/// before `write_compile_result` rewrites its `sources`. That rewrite is
/// the same for every compile in a session, so equal JSON here means an
/// equal map file.
#[derive(PartialEq)]
enum Outcome {
    Compiled { css: String, map: Option<String> },
    Failed(String),
}

impl Outcome {
    fn of(result: &grass::Result<(String, Option<SourceMapData>)>, embed_sources: bool) -> Self {
        match result {
            Ok((css, map)) => Self::Compiled {
                css: css.clone(),
                map: map.as_ref().map(|m| m.to_json(None, embed_sources)),
            },
            Err(e) => Self::Failed(e.to_string()),
        }
    }
}

/// Writes one compile's result and prints its `Compiled` line (or, on
/// failure, lets `write_compile_result` print the error).
fn write_and_announce(
    args: &WatchArgs,
    compile_result: grass::Result<(String, Option<SourceMapData>)>,
) -> io::Result<()> {
    if write_compile_result(compile_result, &args.write_config)? {
        println!(
            "{} Compiled {} to {}.",
            timestamp::now_utc_minute(),
            args.input,
            args.output
        );
    }
    // On failure, the error was already printed to stderr by
    // `write_compile_result`; watch mode just keeps going.

    io::stdout().flush()
}

fn notify_to_io_err(e: notify::Error) -> io::Error {
    io::Error::other(e.to_string())
}

mod timestamp {
    /// `[YYYY-MM-DD HH:MM]` in UTC, matching dart-sass's watch-message
    /// timestamp format (minute precision, bracketed) but not its timezone
    /// (local wall-clock) -- see the module doc comment.
    pub(super) fn now_utc_minute() -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let total_secs = now.as_secs() as i64;
        let days = total_secs.div_euclid(86400);
        let secs_of_day = total_secs.rem_euclid(86400);
        let (y, m, d) = civil_from_days(days);
        let hh = secs_of_day / 3600;
        let mm = (secs_of_day % 3600) / 60;
        format!("[{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}]")
    }

    /// Howard Hinnant's `civil_from_days` (public domain):
    /// <http://howardhinnant.github.io/date_algorithms.html>
    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = if m <= 2 { y + 1 } else { y };
        (y, m, d)
    }

    #[cfg(test)]
    mod test {
        use super::civil_from_days;

        #[test]
        fn known_date() {
            // 20642 days after 1970-01-01 is 2026-07-08 (verified via
            // Python: `(date(2026, 7, 8) - date(1970, 1, 1)).days`).
            assert_eq!(civil_from_days(20642), (2026, 7, 8));
        }

        #[test]
        fn epoch() {
            assert_eq!(civil_from_days(0), (1970, 1, 1));
        }
    }
}

#[cfg(test)]
mod test {
    use std::sync::{Arc, Mutex};

    use notify::{EventHandler, WatcherKind};

    use super::*;
    use crate::SourceMapUrls;

    type Hook = Box<dyn FnOnce() + Send>;

    /// Registers nothing, but runs an armed hook inside the next `watch`
    /// call: an edit that lands while a registration is being made, the
    /// window in which notify's backends can miss it (#58).
    struct FakeWatcher(Arc<Mutex<Option<Hook>>>);

    impl Watcher for FakeWatcher {
        fn new<F: EventHandler>(_: F, _: NotifyConfig) -> notify::Result<Self> {
            Err(notify::Error::generic("constructed directly in tests"))
        }

        fn watch(&mut self, _: &Path, _: RecursiveMode) -> notify::Result<()> {
            let hook = self.0.lock().unwrap().take();
            if let Some(hook) = hook {
                hook();
            }
            Ok(())
        }

        fn unwatch(&mut self, _: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    struct Session {
        dir: tempfile::TempDir,
        hook: Arc<Mutex<Option<Hook>>>,
        dep_watcher: DepWatcher,
    }

    impl Session {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let hook = Arc::new(Mutex::new(None));
            let dep_watcher = DepWatcher::new(
                Box::new(FakeWatcher(Arc::clone(&hook))),
                Some(dir.path().to_path_buf()),
                &[],
                dir.path(),
            )
            .unwrap();
            Self {
                dir,
                hook,
                dep_watcher,
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn write_input(&self, contents: &str) {
            std::fs::write(self.path("in.scss"), contents).unwrap();
        }

        /// The next registration change writes `contents` to the input.
        fn edit_during_next_watch(&self, contents: &'static str) {
            let input = self.path("in.scss");
            *self.hook.lock().unwrap() = Some(Box::new(move || {
                std::fs::write(input, contents).unwrap();
            }));
        }

        fn compile(&mut self, force_rescan: bool) -> String {
            let input = self.path("in.scss").to_string_lossy().into_owned();
            let output = self.path("out.css").to_string_lossy().into_owned();
            let options = Options::default().dependency_tracking(true);
            let args = WatchArgs {
                input: &input,
                output: &output,
                options: &options,
                write_config: WriteConfig {
                    output_arg: Some(&output),
                    error_css_enabled: true,
                    unicode_error_messages: false,
                    generate_source_map: false,
                    embed_source_map: false,
                    embed_sources: false,
                    source_map_urls: SourceMapUrls::Relative,
                },
                load_paths: &[],
                poll: true,
            };
            compile_and_watch(&args, &mut self.dep_watcher, force_rescan).unwrap();
            assert!(
                self.hook.lock().unwrap().is_none(),
                "the armed edit never ran"
            );
            std::fs::read_to_string(self.path("out.css")).unwrap()
        }
    }

    // #58: the repair lands after the failed compile read the input but
    // while the error fallback is being registered. A poll watcher's
    // snapshot would absorb it, so only a follow-up compile can see it.
    #[test]
    fn edit_during_error_fallback_registration_is_compiled() {
        let mut session = Session::new();
        session.write_input("a { b: c }");
        assert!(session.compile(true).contains("b: c"));

        session.write_input("a { b: ");
        session.edit_during_next_watch("a { b: e }");
        let css = session.compile(false);
        assert!(css.contains("b: e"), "stale output: {css}");
    }

    // The mirror case: an edit while recovery re-registers the precise
    // directories.
    #[test]
    fn edit_during_recovery_registration_is_compiled() {
        let mut session = Session::new();
        session.write_input("a { b: ");
        assert!(session.compile(true).starts_with("/* Error:"));

        session.write_input("a { b: e }");
        session.edit_during_next_watch("a { b: f }");
        let css = session.compile(false);
        assert!(css.contains("b: f"), "stale output: {css}");
    }

    // `compile_and_watch` compiles again until `update` reports no change,
    // so reapplying the same outcome must report none.
    #[test]
    fn update_reports_only_real_registration_changes() {
        let mut session = Session::new();
        let entry = Some(vec![session.path("in.scss")]);
        let other = session.path("other");
        std::fs::create_dir(&other).unwrap();
        let with_partial = Some(vec![session.path("in.scss"), other.join("_p.scss")]);
        let update = |session: &mut Session, files: &Option<Vec<PathBuf>>| {
            session.dep_watcher.update(files.clone())
        };

        assert!(
            update(&mut session, &entry),
            "dropping the startup fallback"
        );
        assert!(!update(&mut session, &entry), "same files again");
        assert!(update(&mut session, &with_partial), "a new directory");
        assert!(
            !update(&mut session, &with_partial),
            "same directories again"
        );
        assert!(update(&mut session, &None), "installing the error fallback");
        assert!(!update(&mut session, &None), "fallback already installed");
        assert!(update(&mut session, &with_partial), "recovering");
        assert!(update(&mut session, &entry), "a directory no longer needed");
        assert!(!update(&mut session, &entry), "settled");
    }
}

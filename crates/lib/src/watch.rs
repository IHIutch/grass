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
//!   on failure, the error -- already handled by `write_rendered_output`,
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
//! poll watcher re-snapshots, FSEvents restarts its stream). On startup,
//! validate the first compile's inputs after registration. If that fails,
//! or a later compile changes registrations, compile again. A follow-up
//! writes and announces only when its output differs, and prints
//! only diagnostics it hasn't already printed (#58; see
//! `compile_and_watch`). Watch compiles therefore collect their
//! `@warn`/`@debug`/deprecation messages in a `BufferingLogger` and print
//! them through `StdLogger` with the compile's result.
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

mod startup;
pub(crate) use startup::StartupFs;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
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
use grass_compiler::{
    codemap::{LineCol, SpanLoc},
    Logger, StdLogger,
};

use crate::{render_compile_result, write_rendered_output, RenderedOutput, WriteConfig};

pub(crate) struct WatchArgs<'a> {
    pub(crate) input: &'a str,
    pub(crate) output: &'a str,
    /// Must read through `fs` and log through `logger`.
    pub(crate) options: &'a Options<'a>,
    pub(crate) fs: &'a StartupFs,
    pub(crate) logger: &'a BufferingLogger,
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
    /// Whether installing the fallback already failed during the current
    /// event batch (see `start_batch`).
    fallback_failed: bool,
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
            fallback_failed: false,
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

    /// Allows one more attempt at installing the fallback. A failed attempt
    /// still counts as a change, because FSEvents restarts its stream even
    /// when adding the path fails; `update` then skips further attempts until
    /// the next batch, so the follow-up compiles still terminate.
    fn start_batch(&mut self) {
        self.fallback_failed = false;
    }

    /// Whether a recursive load-path root already watches `dir`.
    fn covered_by_root(&self, dir: &Path) -> bool {
        self.load_path_roots
            .iter()
            .any(|root| dir.starts_with(root))
    }

    fn covers_directory(&self, dir: &Path) -> bool {
        let (Ok(absolute), Ok(physical)) = (std::path::absolute(dir), std::fs::canonicalize(dir))
        else {
            return false;
        };
        // A watch on a link's target cannot see the link being replaced.
        // Canonicalization can also just change spelling (e.g. Windows
        // verbatim prefixes). In that case verify every component directly.
        if absolute != physical
            && !absolute
                .ancestors()
                .all(|part| std::fs::symlink_metadata(part).is_ok_and(|metadata| metadata.is_dir()))
        {
            return false;
        }
        self.covered_by_root(&physical) || self.precise_dirs.contains(&physical)
    }

    // A required registration must succeed before we count it as coverage.
    // Retry once for a transient backend failure. A permanent failure stops
    // the session, just as a failed initial load-path registration does.
    fn register(watcher: &mut dyn Watcher, dir: &Path, mode: RecursiveMode) -> io::Result<()> {
        watcher
            .watch(dir, mode)
            .or_else(|_| watcher.watch(dir, mode))
            .map_err(|err| io::Error::other(format!("Cannot watch {}: {err}", dir.display())))
    }

    /// `loaded_files` is `Some` (even if empty) exactly when the most recent
    /// compile succeeded and returned `SourceMapData`; `None` on a failed
    /// compile.
    ///
    /// Returns whether it called `watch` or `unwatch`, successfully or not.
    /// The caller must then reconcile, because any such call can miss an
    /// edit (see `compile_and_watch`). Calling `update` again with the same
    /// files makes no call and returns `false`, so the caller's follow-up
    /// compiles terminate. A failed fallback is retried only in the next
    /// batch (see `start_batch`).
    fn update(&mut self, loaded_files: Option<&[PathBuf]>) -> io::Result<bool> {
        let Some(files) = loaded_files.filter(|f| !f.is_empty()) else {
            // Compile failed, or (defensively) reported no loaded files at
            // all -- neither should leave us with less coverage than we
            // already had, so keep whatever was watched before.
            let Some(dir) = self.entry_dir.clone() else {
                return Ok(false);
            };
            if self.fallback_active || self.fallback_failed || self.covered_by_root(&dir) {
                return Ok(false);
            }
            match self.watcher.watch(&dir, RecursiveMode::Recursive) {
                Ok(()) => self.fallback_active = true,
                Err(_) => self.fallback_failed = true,
            }
            return Ok(true);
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
                Self::register(&mut *self.watcher, root, RecursiveMode::Recursive)?;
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
            Self::register(&mut *self.watcher, dir, RecursiveMode::NonRecursive)?;
            changed = true;
        }
        self.precise_dirs = dirs;
        Ok(changed)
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

    // Reconcile even when the initial registrations needed no adjustment:
    // the watcher may not yet have been delivering events during startup.
    let _ = compile_and_watch(&args, &mut dep_watcher, true)?;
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

        let _ = compile_and_watch(&args, &mut dep_watcher, false)?;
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
/// source-map result used by `render_compile_result`; ordinary watch compiles
/// use the dependency-only path so serializer mapping state stays disabled.
fn compile_for_watch(args: &WatchArgs, _report: &mut BatchReport) -> WatchCompileResult {
    #[cfg(test)]
    {
        _report.compiles += 1;
    }
    // Keep invocation and batch markers on the same stream as @debug so
    // the benchmark can identify the edited leaf even with delayed reads.
    if option_env!("GRASS_BENCH_STARTUP") == Some("1") {
        eprintln!("grass-watch-compile");
    }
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
/// after registration, check the startup snapshot or compile again. Both
/// read the inputs after the new registrations are live. A failed startup
/// always needs a follow-up, even if the fallback was already in place.
///
/// A follow-up compile writes and announces its output only when it differs
/// from the last output written, and prints only the diagnostic occurrences
/// this batch hasn't printed yet. An ordinary error, recovery or warning
/// therefore still prints once, and a follow-up that picks up a missed edit
/// prints just what the edit changed. Follow-ups stop once a compile
/// leaves the registrations unchanged.
///
/// The returned report records what it printed and wrote in tests only.
fn compile_and_watch(
    args: &WatchArgs,
    dep_watcher: &mut DepWatcher,
    mut startup: bool,
) -> io::Result<BatchReport> {
    dep_watcher.start_batch();
    let mut report = BatchReport::default();
    let mut printed = PrintedDiagnostics::default();

    if startup {
        args.fs.start();
    }
    let (compile_result, mut loaded_files) = compile_for_watch(args, &mut report);
    report.print_new(&mut printed, args.logger.take());
    let mut written = render_compile_result(compile_result, &args.write_config);
    report.write_and_announce(&written, args)?;

    loop {
        let files = loaded_files.as_deref();
        let changed = dep_watcher.update(files)?;
        let rescan = if std::mem::take(&mut startup) {
            !args.fs.unchanged_after_registration(files, dep_watcher)
        } else {
            changed
        };
        if !rescan {
            if option_env!("GRASS_BENCH_STARTUP") == Some("1") {
                eprintln!("grass-watch-batch-end");
            }
            return Ok(report);
        }
        let (compile_result, files) = compile_for_watch(args, &mut report);
        report.print_new(&mut printed, args.logger.take());
        let output = render_compile_result(compile_result, &args.write_config);
        if output != written {
            report.write_and_announce(&output, args)?;
            written = output;
        }
        loaded_files = files;
    }
}

/// What one `compile_and_watch` call printed and wrote. The bookkeeping
/// exists only in tests; elsewhere this is empty.
#[derive(Debug, Default)]
struct BatchReport {
    #[cfg(test)]
    compiles: usize,
    /// The message of every diagnostic printed, in order.
    #[cfg(test)]
    diagnostics: Vec<String>,
    /// How many outputs were written.
    #[cfg(test)]
    writes: usize,
}

impl BatchReport {
    /// Prints, through `StdLogger`, each occurrence in `diagnostics` beyond
    /// what `printed` already holds. A diagnostic is the same one when it
    /// has the same kind, message and location; a compile that emits it
    /// twice prints it twice.
    fn print_new(&mut self, printed: &mut PrintedDiagnostics, diagnostics: Vec<Diagnostic>) {
        let mut seen: HashMap<DiagnosticKey, usize> = HashMap::new();
        for diagnostic in diagnostics {
            let key = diagnostic.key();
            let occurrence = seen.entry(key.clone()).or_default();
            *occurrence += 1;
            let printed_count = printed.0.entry(key).or_default();
            if *occurrence > *printed_count {
                *printed_count = *occurrence;
                diagnostic.print();
                #[cfg(test)]
                self.diagnostics.push(diagnostic.message);
            }
        }
    }

    /// Writes the output and prints the `Compiled` line (or, on failure,
    /// the error -- see `write_rendered_output`).
    fn write_and_announce(&mut self, output: &RenderedOutput, args: &WatchArgs) -> io::Result<()> {
        #[cfg(test)]
        {
            self.writes += 1;
        }
        if write_rendered_output(output, &args.write_config)? {
            println!(
                "{} Compiled {} to {}.",
                timestamp::now_utc_minute(),
                args.input,
                args.output
            );
        }
        // On failure, the error was already printed to stderr;
        // watch mode just keeps going.
        io::stdout().flush()
    }
}

/// How many times each diagnostic has been printed during one batch: the
/// most occurrences any compile in the batch emitted.
#[derive(Default)]
struct PrintedDiagnostics(HashMap<DiagnosticKey, usize>);

/// A diagnostic's identity across compiles. Each compile loads its own
/// `codemap::File`s, so the location is compared by file name and position.
type DiagnosticKey = (DiagnosticKind, String, String, LineCol);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum DiagnosticKind {
    Debug,
    Warn,
    Deprecation(String),
}

/// One `Logger` call, recorded so it can be printed later.
#[derive(Debug)]
struct Diagnostic {
    kind: DiagnosticKind,
    location: SpanLoc,
    message: String,
}

impl Diagnostic {
    fn key(&self) -> DiagnosticKey {
        (
            self.kind.clone(),
            self.message.clone(),
            self.location.file.name().to_owned(),
            self.location.begin,
        )
    }

    /// Prints it exactly as a single-shot compile would.
    fn print(&self) {
        let location = self.location.clone();
        match &self.kind {
            DiagnosticKind::Debug => StdLogger.debug(location, &self.message),
            DiagnosticKind::Warn => StdLogger.warn(location, &self.message),
            DiagnosticKind::Deprecation(id) => {
                StdLogger.warn_deprecation(location, &self.message, id);
            }
        }
    }
}

/// Records a watch compile's `@warn`/`@debug`/deprecation messages instead
/// of printing them, so `compile_and_watch` can drop a follow-up compile's
/// repeats. They are printed through `StdLogger`, like a single-shot
/// compile's.
#[derive(Debug, Default)]
pub(crate) struct BufferingLogger(RefCell<Vec<Diagnostic>>);

impl BufferingLogger {
    fn take(&self) -> Vec<Diagnostic> {
        self.0.take()
    }

    fn record(&self, kind: DiagnosticKind, location: SpanLoc, message: &str) {
        self.0.borrow_mut().push(Diagnostic {
            kind,
            location,
            message: message.to_owned(),
        });
    }
}

impl Logger for BufferingLogger {
    fn debug(&self, location: SpanLoc, message: &str) {
        self.record(DiagnosticKind::Debug, location, message);
    }

    fn warn(&self, location: SpanLoc, message: &str) {
        self.record(DiagnosticKind::Warn, location, message);
    }

    fn warn_deprecation(&self, location: SpanLoc, message: &str, deprecation_id: &str) {
        let kind = DiagnosticKind::Deprecation(deprecation_id.to_owned());
        self.record(kind, location, message);
    }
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

    use notify::{EventHandler, NullWatcher, WatcherKind};

    use super::*;
    use crate::SourceMapUrls;

    type Hook = Box<dyn FnOnce() + Send>;

    /// Delegates to `inner`, but first runs an armed hook inside the next
    /// `watch` call: an edit that lands while a registration is being made,
    /// the window in which notify's backends can miss it (#58). Running it
    /// before the real `watch` puts the edit ahead of a poll snapshot and
    /// inside FSEvents' stopped stream.
    struct HookedWatcher {
        inner: Box<dyn Watcher>,
        hook: Arc<Mutex<Option<Hook>>>,
    }

    impl Watcher for HookedWatcher {
        fn new<F: EventHandler>(_: F, _: NotifyConfig) -> notify::Result<Self> {
            Err(notify::Error::generic("constructed directly in tests"))
        }

        fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
            let hook = self.hook.lock().unwrap().take();
            if let Some(hook) = hook {
                hook();
            }
            self.inner.watch(path, mode)
        }

        fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
            self.inner.unwatch(path)
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    #[derive(Clone, Copy)]
    enum Backend {
        Null,
        Poll,
        Native,
    }

    impl Backend {
        /// Events are dropped: the tests check what `compile_and_watch`
        /// writes without another event.
        fn watcher(self) -> Box<dyn Watcher> {
            let config = NotifyConfig::default().with_poll_interval(Duration::from_millis(100));
            match self {
                Self::Null => Box::new(NullWatcher),
                Self::Poll => Box::new(PollWatcher::new(|_| {}, config).unwrap()),
                Self::Native => Box::new(RecommendedWatcher::new(|_| {}, config).unwrap()),
            }
        }
    }

    /// `app/in.scss` compiled to `out.css`, optionally with `lib` as a load
    /// path, the way `run` drives a session. `shared` is a sibling directory
    /// nothing watches until a compile loads a file from it.
    struct Session {
        _root: tempfile::TempDir,
        app: PathBuf,
        shared: PathBuf,
        lib: Option<PathBuf>,
        out: PathBuf,
        hook: Arc<Mutex<Option<Hook>>>,
        logger: BufferingLogger,
        dep_watcher: DepWatcher,
    }

    impl Session {
        fn new(backend: Backend, load_path: bool) -> Self {
            let root = tempfile::tempdir().unwrap();
            let base = physical_dir(root.path());
            let app = base.join("app");
            std::fs::create_dir(&app).unwrap();
            let shared = base.join("shared");
            std::fs::create_dir(&shared).unwrap();
            let lib = load_path.then(|| base.join("lib"));
            if let Some(lib) = &lib {
                std::fs::create_dir(lib).unwrap();
            }
            let hook = Arc::new(Mutex::new(None));
            let load_paths: Vec<&Path> = lib.iter().map(PathBuf::as_path).collect();
            let dep_watcher = DepWatcher::new(
                Box::new(HookedWatcher {
                    inner: backend.watcher(),
                    hook: Arc::clone(&hook),
                }),
                Some(app.clone()),
                &load_paths,
                &base,
            )
            .unwrap();
            Self {
                out: base.join("out.css"),
                _root: root,
                app,
                shared,
                lib,
                hook,
                logger: BufferingLogger::default(),
                dep_watcher,
            }
        }

        fn input(&self) -> PathBuf {
            self.app.join("in.scss")
        }

        fn partial(&self) -> PathBuf {
            self.lib.as_ref().unwrap().join("_partial.scss")
        }

        /// The next `watch` call writes `contents` to `path` first.
        fn edit_during_next_watch(&self, path: PathBuf, contents: &'static str) {
            *self.hook.lock().unwrap() = Some(Box::new(move || {
                std::fs::write(path, contents).unwrap();
            }));
        }

        fn compile(&mut self, startup: bool) -> String {
            self.compile_with_report(startup).0
        }

        fn compile_with_report(&mut self, startup: bool) -> (String, BatchReport) {
            let input = self.input().to_string_lossy().into_owned();
            let output = self.out.to_string_lossy().into_owned();
            let load_paths: Vec<&Path> = self.lib.iter().map(PathBuf::as_path).collect();
            let fs = StartupFs::default();
            let options = Options::default()
                .fs(&fs)
                .load_paths(&load_paths)
                .dependency_tracking(true)
                .logger(&self.logger);
            let args = WatchArgs {
                input: &input,
                output: &output,
                options: &options,
                fs: &fs,
                logger: &self.logger,
                write_config: WriteConfig {
                    output_arg: Some(&output),
                    error_css_enabled: true,
                    unicode_error_messages: false,
                    generate_source_map: false,
                    embed_source_map: false,
                    embed_sources: false,
                    source_map_urls: SourceMapUrls::Relative,
                },
                load_paths: &load_paths,
                poll: false,
            };
            let report = compile_and_watch(&args, &mut self.dep_watcher, startup).unwrap();
            assert!(
                self.hook.lock().unwrap().is_none(),
                "the armed edit never ran"
            );
            (std::fs::read_to_string(&self.out).unwrap(), report)
        }
    }

    #[test]
    fn quiet_startup_compiles_once_even_with_a_load_path() {
        let mut session = Session::new(Backend::Null, true);
        std::fs::write(session.partial(), "$x: 1;").unwrap();
        std::fs::write(
            session.input(),
            "@use 'partial'; @warn 'entry'; a { b: partial.$x }",
        )
        .unwrap();
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 1"));
        assert_eq!(report.compiles, 1);
        assert_eq!(report.diagnostics, ["entry"]);
        assert_eq!(report.writes, 1);
    }

    #[test]
    fn initial_failure_still_rescans_before_readiness() {
        let mut session = Session::new(Backend::Null, false);
        std::fs::write(session.input(), "a { b: ").unwrap();
        let (css, report) = session.compile_with_report(true);
        assert!(css.starts_with("/* Error:"));
        assert_eq!(report.compiles, 2);
        assert_eq!(report.writes, 1);
    }

    #[test]
    fn startup_sees_same_length_replacement_during_registration() {
        let mut session = Session::new(Backend::Null, false);
        let leaf = session.app.join("_leaf.scss");
        std::fs::write(&leaf, "$x: 1;").unwrap();
        std::fs::write(session.input(), "@use 'leaf'; a { b: leaf.$x }").unwrap();
        let staged = session.shared.join("replacement");
        std::fs::write(&staged, "$x: 2;").unwrap();
        *session.hook.lock().unwrap() = Some(Box::new(move || {
            std::fs::rename(staged, leaf).unwrap();
        }));
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 2"));
        assert_eq!(report.compiles, 2);
    }

    fn nested_load_path_session() -> (Session, PathBuf) {
        let session = Session::new(Backend::Poll, true);
        let local = session.app.join("nested");
        let library = session.lib.as_ref().unwrap().join("nested");
        std::fs::create_dir(&local).unwrap();
        std::fs::create_dir(&library).unwrap();
        std::fs::write(library.join("_theme.scss"), "$x: 1;").unwrap();
        std::fs::write(session.input(), "@use 'nested/theme'; a { b: theme.$x }").unwrap();
        (session, local)
    }

    #[test]
    fn unwatched_nested_lookup_requires_a_startup_rescan() {
        let (mut session, local) = nested_load_path_session();

        // The empty directory is consulted but has no loaded file. Its
        // parent's non-recursive registration cannot see a later shadow.
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 1"));
        assert!(!session.dep_watcher.covers_directory(&local));
        assert_eq!(report.compiles, 2);
        assert_eq!(report.writes, 1);
    }

    #[test]
    fn negative_probe_outside_registered_directories_requires_a_rescan() {
        use grass::Fs;

        let mut session = Session::new(Backend::Null, false);
        let entry = session.input();
        std::fs::write(&entry, "a { b: c }").unwrap();
        let fs = StartupFs::default();
        fs.start();
        fs.read(&entry).unwrap();
        assert!(!fs.is_file(&session.shared.join("_theme.css")));
        let files = Some(std::slice::from_ref(&entry));
        session.dep_watcher.update(files).unwrap();
        assert!(!fs.unchanged_after_registration(files, &session.dep_watcher));
    }

    #[cfg(unix)]
    #[test]
    fn covered_target_does_not_prove_coverage_of_a_directory_alias() {
        let mut session = Session::new(Backend::Poll, true);
        let lib = session.lib.as_ref().unwrap();
        let empty = lib.join("empty");
        let fallback = lib.join("nested/alias");
        let nested = session.app.join("nested");
        std::fs::create_dir(&empty).unwrap();
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::create_dir(&nested).unwrap();
        std::os::unix::fs::symlink(&empty, nested.join("alias")).unwrap();
        std::fs::write(fallback.join("_theme.scss"), "$x: 1;").unwrap();
        std::fs::write(
            session.input(),
            "@use 'nested/alias/theme'; a { b: theme.$x }",
        )
        .unwrap();

        // The local miss is answered by the listing. Retargeting alias
        // need not produce any event in either app or the load path.
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 1"));
        assert!(session.dep_watcher.covers_directory(&empty));
        assert!(!session.dep_watcher.covers_directory(&nested));
        assert_eq!(report.compiles, 2);
        assert_eq!(report.writes, 1);

        // The alias can also be an ancestor of the queried directory.
        std::fs::create_dir(empty.join("child")).unwrap();
        assert!(session.dep_watcher.covers_directory(&empty.join("child")));
        assert!(!session
            .dep_watcher
            .covers_directory(&nested.join("alias/child")));
    }

    #[cfg(unix)]
    #[test]
    fn entry_link_chain_with_an_unwatched_hop_requires_a_rescan() {
        let mut session = Session::new(Backend::Poll, true);
        let hop = session.shared.join("hop.scss");
        std::fs::write(session.partial(), "a { b: c }").unwrap();
        std::os::unix::fs::symlink(session.partial(), &hop).unwrap();
        std::os::unix::fs::symlink(hop, session.input()).unwrap();
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: c"));
        assert!(!session.dep_watcher.covers_directory(&session.shared));
        assert_eq!(report.compiles, 2);
        assert_eq!(report.writes, 1);
    }

    #[test]
    fn nested_shadow_created_during_registration_wins_before_readiness() {
        let (mut session, local) = nested_load_path_session();
        session.edit_during_next_watch(local.join("_theme.scss"), "@warn 'shadow'; $x: 2;");
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 2"));
        assert_eq!(report.diagnostics, ["shadow"]);
        assert!(session.dep_watcher.covers_directory(&local));
    }

    #[test]
    fn new_local_partial_shadows_load_path_during_startup() {
        let mut session = Session::new(Backend::Null, true);
        std::fs::write(session.partial(), "$x: 1;").unwrap();
        std::fs::write(
            session.input(),
            "@use 'partial'; @warn 'entry'; a { b: partial.$x }",
        )
        .unwrap();
        session.edit_during_next_watch(session.app.join("_partial.scss"), "@warn 'local'; $x: 2;");
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 2"));
        assert_eq!(report.compiles, 2);
        assert_eq!(report.diagnostics, ["entry", "local"]);
    }

    // The directory listing still contains exactly the same symlink.
    // A previously negative is_file probe has become a hit.
    #[cfg(unix)]
    #[test]
    fn dangling_local_symlink_becomes_a_shadow_during_startup() {
        let mut session = Session::new(Backend::Null, true);
        std::fs::write(session.partial(), "$x: 1;").unwrap();
        std::fs::write(session.input(), "@use 'partial'; a { b: partial.$x }").unwrap();
        let target = session.shared.join("target.scss");
        std::os::unix::fs::symlink(&target, session.app.join("_partial.scss")).unwrap();
        session.edit_during_next_watch(target, "$x: 2;");
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 2"));
        assert!(report.compiles >= 2);
        assert!(session.dep_watcher.precise_dirs.contains(&session.shared));
    }

    #[cfg(unix)]
    #[test]
    fn restored_link_with_an_unregistered_target_still_requires_a_rescan() {
        use grass::Fs;

        let mut session = Session::new(Backend::Null, false);
        let target = session.shared.join("target.scss");
        let link = session.input();
        std::fs::write(&target, "a { b: c }").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let fs = StartupFs::default();
        fs.start();
        fs.read(&link).unwrap();

        std::fs::remove_file(&link).unwrap();
        let files = Some(std::slice::from_ref(&link));
        session.dep_watcher.update(files).unwrap();
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(!fs.unchanged_after_registration(files, &session.dep_watcher));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_retargeted_to_identical_contents_updates_coverage() {
        let mut session = Session::new(Backend::Null, false);
        let link = session.app.join("_leaf.scss");
        let first = session.app.join("first.scss");
        let second = session.shared.join("second.scss");
        std::fs::write(&first, "$x: 1;").unwrap();
        std::fs::write(&second, "$x: 1;").unwrap();
        std::os::unix::fs::symlink(first, &link).unwrap();
        std::fs::write(session.input(), "@use 'leaf'; a { b: leaf.$x }").unwrap();
        *session.hook.lock().unwrap() = Some(Box::new(move || {
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(second, link).unwrap();
        }));
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: 1"));
        assert_eq!(report.writes, 1);
        assert!(session.dep_watcher.precise_dirs.contains(&session.shared));
    }

    #[test]
    fn startup_detects_new_ambiguity_and_recovers() {
        let mut session = Session::new(Backend::Null, false);
        std::fs::write(session.app.join("_leaf.scss"), "$x: 1;").unwrap();
        std::fs::write(session.input(), "@use 'leaf'; a { b: leaf.$x }").unwrap();
        let other = session.app.join("leaf.scss");
        session.edit_during_next_watch(other.clone(), "$x: 2;");
        let (css, report) = session.compile_with_report(true);
        assert!(
            css.starts_with("/* Error:") && css.contains("leaf.scss"),
            "{css}"
        );
        assert_eq!(report.writes, 2);
        std::fs::remove_file(other).unwrap();
        let (css, report) = session.compile_with_report(false);
        assert!(css.contains("b: 1"));
        assert_eq!(report.compiles, 2);
    }

    // #58: the repair lands after the failed compile read the input but
    // while the error fallback is being registered. A poll watcher's
    // snapshot would absorb it, so only a follow-up compile can see it.
    #[test]
    fn edit_during_error_fallback_registration_is_compiled() {
        let mut session = Session::new(Backend::Null, false);
        std::fs::write(session.input(), "a { b: c }").unwrap();
        assert!(session.compile(true).contains("b: c"));

        std::fs::write(session.input(), "a { b: ").unwrap();
        session.edit_during_next_watch(session.input(), "a { b: e }");
        let css = session.compile(false);
        assert!(css.contains("b: e"), "stale output: {css}");
    }

    // The mirror case: an edit while recovery re-registers the precise
    // directories.
    #[test]
    fn edit_during_recovery_registration_is_compiled() {
        let mut session = Session::new(Backend::Null, false);
        std::fs::write(session.input(), "a { b: ").unwrap();
        assert!(session.compile(true).starts_with("/* Error:"));

        std::fs::write(session.input(), "a { b: e }").unwrap();
        session.edit_during_next_watch(session.input(), "a { b: f }");
        let css = session.compile(false);
        assert!(css.contains("b: f"), "stale output: {css}");
    }

    /// Starts a session whose entry warns, then switches the entry to also
    /// `@use` `shared/_vars.scss`. Registering `shared` is the next `watch`
    /// call, so an edit armed for it lands after the first compile of the
    /// returned batch read `_vars.scss`.
    fn session_adding_shared_dependency() -> Session {
        let mut session = Session::new(Backend::Null, false);
        std::fs::write(session.shared.join("_vars.scss"), "$x: 1;").unwrap();
        std::fs::write(session.input(), "@warn 'entry';\na { b: c }").unwrap();
        let (css, report) = session.compile_with_report(true);
        assert!(css.contains("b: c"));
        assert_eq!(report.diagnostics, ["entry"], "startup prints once");
        assert_eq!(report.writes, 1, "startup writes once");

        std::fs::write(
            session.input(),
            "@use '../shared/vars';\n@warn 'entry';\na { b: vars.$x }",
        )
        .unwrap();
        session
    }

    // A missed edit that changes only the CSS: the follow-up writes the new
    // CSS but doesn't repeat the unchanged warning.
    #[test]
    fn follow_up_with_new_css_does_not_repeat_warnings() {
        let mut session = session_adding_shared_dependency();
        session.edit_during_next_watch(session.shared.join("_vars.scss"), "$x: 2;");
        let (css, report) = session.compile_with_report(false);
        assert!(css.contains("b: 2"), "stale output: {css}");
        assert_eq!(report.diagnostics, ["entry"]);
        assert_eq!(report.writes, 2, "b: 1, then b: 2");
    }

    // A missed edit that changes only the diagnostics: the follow-up prints
    // just the new warning and rewrites nothing.
    #[test]
    fn follow_up_with_new_warning_prints_only_that_warning() {
        let mut session = session_adding_shared_dependency();
        session.edit_during_next_watch(session.shared.join("_vars.scss"), "$x: 1;\n@warn 'vars';");
        let (css, report) = session.compile_with_report(false);
        assert!(css.contains("b: 1"), "unexpected output: {css}");
        assert_eq!(report.diagnostics, ["entry", "vars"]);
        assert_eq!(report.writes, 1, "the CSS didn't change");
    }

    // A compile can emit the same diagnostic more than once (`@warn` is
    // deduplicated per span, `@debug` is not). Each occurrence prints once,
    // and a follow-up repeating them prints none again.
    #[test]
    fn repeated_occurrences_are_counted() {
        let mut session = session_adding_shared_dependency();
        session.edit_during_next_watch(session.shared.join("_vars.scss"), "$x: 2;");
        std::fs::write(
            session.input(),
            "@use '../shared/vars';\n@mixin d { @debug 'twice'; }\n\
             a { @include d; @include d; b: vars.$x }",
        )
        .unwrap();
        let (css, report) = session.compile_with_report(false);
        assert!(css.contains("b: 2"), "stale output: {css}");
        assert_eq!(report.diagnostics, ["\"twice\"", "\"twice\""]);
        assert_eq!(report.writes, 2);
    }

    /// #58's verification case on a real backend: an already loaded partial
    /// in a separate load path changes after recovery unwatches the load
    /// path and before it is registered again. The final CSS must reflect it
    /// without another filesystem event.
    fn assert_load_path_edit_during_recovery_is_compiled(backend: Backend) {
        let mut session = Session::new(backend, true);
        std::fs::write(session.partial(), "$x: 1;").unwrap();
        let entry = "@use 'partial';\na { b: partial.$x }";
        std::fs::write(session.input(), entry).unwrap();
        assert!(session.compile(true).contains("b: 1"));

        std::fs::write(session.input(), "@use 'partial';\na { b: ").unwrap();
        assert!(session.compile(false).starts_with("/* Error:"));

        // Recovery drops the fallback and unwatches the load path; the
        // load path's re-registration is the next `watch` call.
        std::fs::write(session.input(), entry).unwrap();
        session.edit_during_next_watch(session.partial(), "$x: 2;");
        let css = session.compile(false);
        assert!(css.contains("b: 2"), "stale output: {css}");
    }

    #[test]
    fn load_path_edit_during_recovery_is_compiled_when_polling() {
        assert_load_path_edit_during_recovery_is_compiled(Backend::Poll);
    }

    #[test]
    fn load_path_edit_during_recovery_is_compiled_with_native_watcher() {
        assert_load_path_edit_during_recovery_is_compiled(Backend::Native);
    }

    // `compile_and_watch` compiles again until `update` reports no change,
    // so reapplying the same outcome must report none.
    #[test]
    fn update_reports_only_real_registration_changes() {
        let mut session = Session::new(Backend::Null, false);
        let entry = Some(vec![session.input()]);
        let other = session.app.join("other");
        std::fs::create_dir(&other).unwrap();
        let with_partial = Some(vec![session.input(), other.join("_p.scss")]);
        let update = |session: &mut Session, files: &Option<Vec<PathBuf>>| {
            session.dep_watcher.update(files.as_deref()).unwrap()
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

    /// Fails every `watch`, like FSEvents adding a path that cannot be
    /// watched (it still restarts its stream).
    struct FailingWatcher;

    impl Watcher for FailingWatcher {
        fn new<F: EventHandler>(_: F, _: NotifyConfig) -> notify::Result<Self> {
            Ok(Self)
        }

        fn watch(&mut self, _: &Path, _: RecursiveMode) -> notify::Result<()> {
            Err(notify::Error::generic("cannot watch"))
        }

        fn unwatch(&mut self, _: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    #[test]
    fn restoring_a_load_path_cannot_silently_lose_coverage() {
        let mut session = Session::new(Backend::Null, true);
        // Startup registered the root. Dropping the fallback now removes it
        // and forces a second registration, which this backend refuses.
        session.dep_watcher.watcher = Box::new(FailingWatcher);
        let files = vec![session.input(), session.partial()];
        let err = session.dep_watcher.update(Some(&files)).unwrap_err();
        assert!(err
            .to_string()
            .contains(session.lib.unwrap().to_str().unwrap()));
    }

    #[test]
    fn failed_precise_watch_is_not_recorded_as_installed() {
        let mut session = Session::new(Backend::Null, false);
        session.dep_watcher.watcher = Box::new(FailingWatcher);
        let files = vec![session.input()];
        assert!(session.dep_watcher.update(Some(&files)).is_err());
        assert!(session.dep_watcher.precise_dirs.is_empty());
    }

    // A failed fallback attempt still restarts FSEvents' stream, so it
    // earns one follow-up compile, but no retry until the next batch.
    #[test]
    fn failed_fallback_attempt_is_retried_once_per_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut dep_watcher = DepWatcher {
            watcher: Box::new(FailingWatcher),
            entry_dir: Some(dir.path().to_path_buf()),
            load_path_roots: HashSet::new(),
            precise_dirs: HashSet::new(),
            fallback_active: false,
            fallback_failed: false,
        };

        assert!(dep_watcher.update(None).unwrap(), "the failed attempt");
        assert!(
            !dep_watcher.update(None).unwrap(),
            "no retry in the same batch"
        );
        dep_watcher.start_batch();
        assert!(
            dep_watcher.update(None).unwrap(),
            "retried in the next batch"
        );
        assert!(!dep_watcher.fallback_active);
    }
}

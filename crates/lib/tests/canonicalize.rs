//! Canonical file paths follow dart-sass's `canonicalize` (`lib/src/io.dart`):
//! `absolute` plus lexical `normalize`, with per-component case correction
//! on macOS and Windows, and no symlink resolution. Every expectation here
//! was captured from `sass@1.101.0` on the same fixture layout.

use std::{path::Path, process::Command};

fn grass_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_grass"))
}

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Compiles `entry` (relative to `dir`) with the CLI, writing `out.css` and
/// `out.css.map`, and returns `(css, map)`.
fn compile_in(dir: &Path, entry: &str) -> (String, String) {
    let output = grass_cmd()
        .current_dir(dir)
        .args([entry, "out.css"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        std::fs::read_to_string(dir.join("out.css")).unwrap(),
        std::fs::read_to_string(dir.join("out.css.map")).unwrap(),
    )
}

// Ground truth: `sass sym.scss` -> `.a` emitted twice: a symlink and its
// target are two canonical URLs, so two modules.
#[cfg(unix)]
#[test]
fn symlinked_partial_is_a_separate_module() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("real/_a.scss"), ".a {\n  x: 1;\n}\n");
    std::fs::create_dir(dir.join("linked")).unwrap();
    std::os::unix::fs::symlink("../real/_a.scss", dir.join("linked/_a.scss")).unwrap();
    write(
        &dir.join("sym.scss"),
        "@use \"real/a\";\n@use \"linked/a\" as la;\n",
    );

    let css = grass::from_path(dir.join("sym.scss"), &grass::Options::default()).unwrap();
    assert_eq!(css, ".a {\n  x: 1;\n}\n\n.a {\n  x: 1;\n}\n");
}

// Ground truth: `sass dirlink.scss o.css` -> "sources":["linklib/_b.scss"]
// (not the symlink target `pkgstore/lib/_b.scss`).
#[cfg(unix)]
#[test]
fn source_map_keeps_symlinked_directory_spelling() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("pkgstore/lib/_b.scss"), ".b {\n  y: 2;\n}\n");
    std::os::unix::fs::symlink("pkgstore/lib", dir.join("linklib")).unwrap();
    write(&dir.join("dirlink.scss"), "@use \"linklib/b\";\n");

    let (css, map) = compile_in(dir, "dirlink.scss");
    assert_eq!(
        css,
        ".b {\n  y: 2;\n}\n\n/*# sourceMappingURL=out.css.map */\n"
    );
    assert!(
        map.contains("\"sources\":[\"linklib/_b.scss\"]"),
        "got: {map}"
    );
}

// Ground truth: `sass rel.scss o.css` -> `.sibling { z: 3; }`, sources
// ["links/_sibling.scss"]. `links/_x.scss` links to `pkg/_x.scss`, whose
// `@use "sibling"` resolves next to the link, where dart-sass's canonical
// URL for it lives. `pkg/` has no `_sibling.scss`.
#[cfg(unix)]
#[test]
fn relative_use_resolves_next_to_the_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("pkg/_x.scss"), "@use \"sibling\";\n");
    std::fs::create_dir(dir.join("links")).unwrap();
    std::os::unix::fs::symlink("../pkg/_x.scss", dir.join("links/_x.scss")).unwrap();
    write(&dir.join("links/_sibling.scss"), ".sibling {\n  z: 3;\n}\n");
    write(&dir.join("rel.scss"), "@use \"links/x\";\n");

    let (css, map) = compile_in(dir, "rel.scss");
    assert_eq!(
        css,
        ".sibling {\n  z: 3;\n}\n\n/*# sourceMappingURL=out.css.map */\n"
    );
    assert!(
        map.contains("\"sources\":[\"links/_sibling.scss\"]"),
        "got: {map}"
    );
}

// Ground truth: `sass --source-map-urls=absolute <tmp>/alias/in.scss`, where
// `alias -> real` and `in.scss` is `@use "b"` -> "sources":
// ["file://<tmp>/alias/_b.scss"]. On macOS `<tmp>` also sits under the
// `/var` -> `/private/var` symlink, which dart-sass leaves unresolved too.
#[cfg(unix)]
#[test]
fn partial_through_symlinked_directory_keeps_link_path() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("real/in.scss"), "@use \"b\";\n");
    write(&dir.join("real/_b.scss"), "a {\n  b: c;\n}\n");
    std::os::unix::fs::symlink("real", dir.join("alias")).unwrap();
    let entry = dir.join("alias/in.scss");

    let output = grass_cmd()
        .current_dir(dir)
        .args(["--source-map-urls=absolute"])
        .arg(&entry)
        .arg("out.css")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let map = std::fs::read_to_string(dir.join("out.css.map")).unwrap();
    let expected = format!(
        "\"sources\":[\"file://{}\"]",
        dir.join("alias/_b.scss").to_string_lossy()
    );
    assert!(
        map.contains(&expected),
        "got: {map}\nwant substring: {expected}"
    );
}

// Ground truth (macOS): `sass case.scss o.css` with `@use "REAL/A"` and an
// on-disk `real/_a.scss` -> sources ["real/_a.scss"], and a second
// `@use "real/a"` is the same module (`.a` emitted once).
#[cfg(any(target_os = "macos", windows))]
#[test]
fn case_variants_canonicalize_to_the_on_disk_spelling() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("real/_a.scss"), ".a {\n  x: 1;\n}\n");
    write(
        &dir.join("case.scss"),
        "@use \"REAL/A\";\n@use \"real/a\" as other;\n",
    );

    let (css, map) = compile_in(dir, "case.scss");
    assert_eq!(
        css,
        ".a {\n  x: 1;\n}\n\n/*# sourceMappingURL=out.css.map */\n"
    );
    assert!(map.contains("\"sources\":[\"real/_a.scss\"]"), "got: {map}");
}

#[test]
fn std_fs_canonicalize_reports_missing_paths() {
    use grass::Fs;
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing.scss");
    let err = grass::StdFs.canonicalize(&missing).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn std_fs_canonicalize_is_lexical() {
    use grass::Fs;
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("a/b.scss"), "");
    let dotted = tmp.path().join("a/./x/../b.scss");
    std::fs::create_dir(tmp.path().join("a/x")).unwrap();
    assert_eq!(
        grass::StdFs.canonicalize(&dotted).unwrap(),
        tmp.path().join("a/b.scss")
    );
}

// Ground truth (macOS): with only `_Ä.scss` on disk, `sass main.scss` for
// `@use "Ä"; @use "ä" as other;` emits `.u` once. The filesystem matches the
// non-ASCII case variant, and dart-sass takes the on-disk name from
// `realpath`, so both URLs are one module.
#[cfg(target_os = "macos")]
#[test]
fn non_ascii_case_variants_are_one_module() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("_Ä.scss"), ".u {\n  x: 1;\n}\n");
    write(
        &dir.join("main.scss"),
        "@use \"Ä\";\n@use \"ä\" as other;\n",
    );

    let (css, _map) = compile_in(dir, "main.scss");
    assert_eq!(
        css,
        ".u {\n  x: 1;\n}\n\n/*# sourceMappingURL=out.css.map */\n"
    );
}

// Ground truth: with `alias -> pkg/sub`, `sass alias/../in.scss` compiles
// `./in.scss` (`..` is removed lexically), not `pkg/in.scss`.
#[cfg(unix)]
#[test]
fn entry_dot_dot_through_symlink_is_lexical() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("pkg/in.scss"), ".pkg {\n  a: 1;\n}\n");
    write(&dir.join("in.scss"), ".top {\n  a: 2;\n}\n");
    std::fs::create_dir(dir.join("pkg/sub")).unwrap();
    std::os::unix::fs::symlink("pkg/sub", dir.join("alias")).unwrap();

    let output = grass_cmd()
        .current_dir(dir)
        .arg("alias/../in.scss")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b".top {\n  a: 2;\n}\n");
}

// Ground truth (macOS): `@use` spelled with a decomposed `e` + U+0301 finds
// an on-disk NFC `_é.scss` (APFS ignores normalization); `sass` compiles it.
#[cfg(target_os = "macos")]
#[test]
fn decomposed_unicode_import_finds_composed_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("_\u{e9}.scss"), ".e {\n  x: 1;\n}\n");
    write(&dir.join("main.scss"), "@use \"e\u{301}\";\n");

    let (css, _map) = compile_in(dir, "main.scss");
    assert_eq!(
        css,
        ".e {\n  x: 1;\n}\n\n/*# sourceMappingURL=out.css.map */\n"
    );
}

// Ground truth (macOS): `sass IN.SCSS out.css` for an on-disk `in.scss`
// -> "sources":["in.scss"].
#[cfg(target_os = "macos")]
#[test]
fn entry_source_map_uses_on_disk_case() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("in.scss"), "a {\n  b: c;\n}\n");

    let (_css, map) = compile_in(dir, "IN.SCSS");
    assert!(map.contains("\"sources\":[\"in.scss\"]"), "got: {map}");
}

// Ground truth: `sass ACTUAL/CHILD/../IN.SCSS` (on-disk `actual/in.scss`)
// -> "sources":["actual/in.scss"]; the case of components before `..` is
// corrected too.
#[cfg(target_os = "macos")]
#[test]
fn entry_source_map_corrects_case_before_dot_dot() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("actual/in.scss"), "a {\n  b: c;\n}\n");
    std::fs::create_dir(dir.join("actual/child")).unwrap();

    let (_css, map) = compile_in(dir, "ACTUAL/CHILD/../IN.SCSS");
    assert!(
        map.contains("\"sources\":[\"actual/in.scss\"]"),
        "got: {map}"
    );
}

// Ground truth: with only `_straße.scss` on disk, `@use "strasse"` compiles
// on macOS (the filesystem folds `ß` to `ss`), so a directory with non-ASCII
// names can't rule out an ASCII spelling from its listing.
#[cfg(target_os = "macos")]
#[test]
fn ascii_import_finds_non_ascii_case_folded_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("_straße.scss"), ".s {\n  x: 1;\n}\n");
    write(&dir.join("main.scss"), "@use \"strasse\";\n");

    let (css, _map) = compile_in(dir, "main.scss");
    assert_eq!(
        css,
        ".s {\n  x: 1;\n}\n\n/*# sourceMappingURL=out.css.map */\n"
    );
}

// A drive-relative entry such as `C:..\in.scss` resolves `..` against the
// drive's current directory, not lexically after the drive prefix. Not run
// in CI (no Windows test job).
#[cfg(windows)]
#[test]
fn drive_relative_entry_resolves_against_current_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("in.scss"), ".top {\n  a: 1;\n}\n");
    write(&dir.join("sub/in.scss"), ".sub {\n  a: 2;\n}\n");
    let drive = &dir.to_str().unwrap()[..2];

    let output = grass_cmd()
        .current_dir(dir.join("sub"))
        .arg(format!("{drive}..\\in.scss"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b".top {\n  a: 1;\n}\n");
}

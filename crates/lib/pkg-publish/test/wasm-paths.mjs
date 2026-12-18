import assert from "node:assert/strict";
import fs, { existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { tmpdir } from "node:os";
import { basename, dirname, join, parse, resolve, toNamespacedPath } from "node:path";

const installed = await import("../index.js");
process.env.GRASS_FORCE_WASM = "1";
const wasm = await import("../index.js?paths");
assert.equal(wasm.implementation, "wasm");
const engines = installed.implementation === "native" ? [installed, wasm] : [wasm];

// Compare the native wrapper too whenever the package has an addon for this host.
const root = mkdtempSync(join(tmpdir(), "grass-paths-"));
const real = join(root, "Real");
const alias = join(root, "Alias");
const linkType = process.platform === "win32" ? "junction" : "dir";
const driveRootTest = process.platform === "win32" && process.argv.includes("--drive-root");
const entry = join(root, "main.scss");
const rule = ".item {\n  x: 1;\n}";

function denyAccess() {
  throw Object.assign(new Error("denied"), { code: "EACCES" });
}

try {
  mkdirSync(real);
  writeFileSync(join(real, "_Item.scss"), rule);
  symlinkSync(real, alias, linkType);
  writeFileSync(entry, '@use "Real/Item"; @use "Alias/Item" as other;');
  for (const engine of engines) {
    const result = engine.compile(entry, { sourceMap: true });
    assert.equal(result.css, rule + "\n\n" + rule);
    assert.match(result.sourceMap.sources[1], /Alias[/\\]_Item\.scss$/);
  }

  if (existsSync(join(root, "real", "_item.scss"))) {
    writeFileSync(entry, '@use "real/item"; @use "Real/Item" as other;');
    for (const engine of engines) {
      const result = engine.compile(entry, { sourceMap: true });
      assert.equal(result.css, rule);
      assert.match(result.sourceMap.sources[0], /Real[/\\]_Item\.scss$/);
    }
    // Dart Sass 1.101.0 preserves directory-link spelling but corrects
    // file-link case. Native Grass currently folds both ASCII variants.
    writeFileSync(entry, '@use "alias/item"; @use "Alias/Item" as other;');
    assert.equal(wasm.compile(entry).css, rule + "\n\n" + rule);
    const { native } = fs.realpathSync;
    try {
      fs.realpathSync.native = denyAccess;
      assert.equal(wasm.compile(entry).css, rule + "\n\n" + rule);
    } finally {
      fs.realpathSync.native = native;
    }
    if (process.platform !== "win32") {
      symlinkSync(join(real, "_Item.scss"), join(root, "_File.scss"));
      writeFileSync(entry, '@use "file"; @use "File" as other;');
      for (const engine of engines) assert.equal(engine.compile(entry).css, rule);
    }
  }

  // Only ASCII case variants are folded when recovering a link name.
  symlinkSync(real, join(root, "Älias"), linkType);
  if (existsSync(join(root, "älias", "_Item.scss"))) {
    writeFileSync(entry, '@use "Älias/Item"; @use "älias/Item" as other;');
    for (const engine of engines) assert.equal(engine.compile(entry).css, rule + "\n\n" + rule);
  }

  const cwd = process.cwd();
  process.chdir(real);
  try {
    for (const engine of engines) {
      assert.equal(engine.compileString('@use "Item";', { loadPaths: ["."] }).css, rule);
    }
    assert.throws(() => wasm.compileString('@use "Item";'), /find stylesheet/);
    mkdirSync("first");
    // A leading dot alone is not an extension. The parser must see the
    // basename even if Windows diagnostics use backslash separators.
    for (const name of ["first/.css", "first/.sass"]) {
      writeFileSync(name, "$x: 1; .item { x: $x; }");
      for (const engine of engines) {
        assert.equal(engine.compile(name).css, rule);
        assert.equal(engine.compile(resolve(name)).css, rule);
      }
    }
    writeFileSync("first/_Item.scss", rule);
    writeFileSync("first/_nested.scss", '@use "Item";');
    writeFileSync("_Item.scss", '@error "wrong cwd";');
    const options = { loadPaths: ["first", "."] };
    assert.equal(wasm.compileString('@use "Item";', options).css, rule);
    assert.equal(wasm.compileString('@use "Item.scss";', options).css, rule);
    assert.equal(wasm.compileString('@use "nested";', options).css, rule);
    assert.throws(() => wasm.compileString('@use "Item";', { loadPaths: ["missing"] }),
      /find stylesheet/);
    // Grass has always accepted directory-qualified and absolute imports
    // from strings, even without a load path. Compare with the same file
    // loaded through an explicit path, which Dart Sass also supports.
    const absolute = resolve("first/Item").replace(/\\/g, "/");
    for (const engine of engines) {
      const expected = engine.compileString('@use "first/Item";', { loadPaths: ["."] }).css;
      for (const name of ["first/Item", "first/Item.scss", absolute]) {
        assert.equal(engine.compileString(`@use "${name}" as item;`).css, expected);
      }
    }
    // Direct CSS imports in Grass prefer the full file over the partial.
    // A missing load path must not disable the direct lookup.
    writeFileSync("theme.css", rule);
    writeFileSync("_theme.css", ".partial { x: 2; }");
    writeFileSync("first/theme.css", ".preferred { x: 3; }");
    writeFileSync("_über.scss", rule);
    const cssPath = resolve("theme.css").replace(/\\/g, "/");
    for (const engine of engines) {
      const expected = engine.compile("theme.css").css;
      for (const path of ["./theme.css", "theme.css", cssPath]) {
        for (const loadPaths of [[], ["missing"], ["."], [process.cwd()], ["missing", process.cwd()]]) {
          assert.equal(engine.compileString(`@use "${path}" as theme;`, { loadPaths }).css, expected);
        }
      }
      assert.equal(engine.compileString('@use "über" as item;', { loadPaths: ["missing"] }).css, rule);
    }
    assert.equal(wasm.compileString('@use "./theme.css";', options).css,
      ".preferred {\n  x: 3;\n}");
    // A different directory with both files still has a genuine conflict.
    writeFileSync("first/_theme.css", ".partial { x: 2; }");
    assert.throws(() => wasm.compileString('@use "./theme.css";', { loadPaths: [resolve("first")] }),
      /not clear which file to import/);
    writeFileSync("_Item.scss", rule);
    writeFileSync("first/_ambiguous.scss", rule);
    writeFileSync("first/ambiguous.scss", rule);
    assert.throws(() => wasm.compileString('@use "ambiguous";', options),
      /Found:\n  first[/\\]_ambiguous\.scss\n  first[/\\]ambiguous\.scss/);
    writeFileSync("_ambiguous.scss", rule);
    writeFileSync("ambiguous.scss", rule);
    for (const engine of engines) {
      assert.throws(() => engine.compileString('@use "ambiguous";', { loadPaths: ["."] }),
        /Found:\n  _ambiguous\.scss\n  ambiguous\.scss/);
    }
    writeFileSync("Bad.scss", '@error "relative";');
    writeFileSync("stdin", '@use "Item";');
    const insensitive = existsSync("_item.scss");
    for (const engine of engines) {
      assert.equal(engine.compile("./stdin").css, rule);
      assert.equal(engine.compile("stdin").css, rule);
      const result = engine.compile(insensitive ? "./_item.scss" : "./_Item.scss", { sourceMap: true });
      assert.deepEqual(result.sourceMap.sources, ["_Item.scss"]);
      assert.throws(() => engine.compile(insensitive ? "./bad.scss" : "./Bad.scss"), (err) =>
        err.message.includes("Bad.scss") && !err.message.includes("Real"));
    }

    // CI supplies a disposable subst drive. Its working directory is now
    // Real, so listing S: instead of S:/ would miss the sibling.
    if (driveRootTest) {
      const drive = parse(root).root;
      writeFileSync(join(drive, "_sibling.scss"), rule, { flag: "wx" });
      const main = join(drive, "main.scss");
      writeFileSync(main, '@use "sibling"; @use "../sibling" as other;', { flag: "wx" });
      for (const engine of engines) assert.equal(engine.compile(main).css, rule);
      const rooted = join(drive, "_sibling.scss").slice(2);
      const rootedResult = wasm.compile(rooted, { sourceMap: true });
      assert.equal(rootedResult.css, rule);
      assert.deepEqual(rootedResult.sourceMap.sources, [rooted]);
      writeFileSync(join(drive, "_index.scss"), rule, { flag: "wx" });
      writeFileSync(entry, '@use ".." as root;');
      for (const engine of engines) assert.equal(engine.compile(entry).css, rule);

      // Drive-relative paths use the drive's working directory, even when
      // the entry is on the same drive in a different directory.
      writeFileSync("_theme.scss", rule);
      writeFileSync(join(root, "_theme.scss"), '@error "wrong theme";');
      writeFileSync(entry, '@use "' + drive.slice(0, 2) + 'theme" as theme;');
      for (const engine of engines) assert.equal(engine.compile(entry).css, rule);
    }
  } finally {
    process.chdir(cwd);
  }

  if (driveRootTest) {
    assert.notEqual(parse(cwd).root, parse(root).root);
    writeFileSync(entry, '@use "/sibling";');
    for (const engine of engines) assert.equal(engine.compile(entry).css, rule);
    assert.equal(wasm.compile(toNamespacedPath(entry)).css, rule);
  }

  // Explicit CSS imports probe the full name before the partial. A
  // non-ASCII miss also forces file and directory probes past the listing.
  const stat = fs.statSync;
  const probes = [];
  fs.statSync = (path, options) => {
    probes.push({ path, options });
    if (path.endsWith("blocked.css") && !path.endsWith("_blocked.css")) {
      throw Object.assign(new Error("denied"), { code: "EACCES" });
    }
    return stat(path, options);
  };
  syncBuiltinESMExports();
  try {
    writeFileSync(join(root, "_blocked.css"), rule);
    writeFileSync(entry, '@use "blocked.css";');
    assert.equal(wasm.compile(entry).css, rule);
    writeFileSync(entry, '@use "absént" as missing;');
    assert.throws(() => wasm.compile(entry), /find stylesheet/);
    assert.ok(probes.some(({ path }) => path.endsWith("blocked.css")));
    assert.ok(probes.some(({ path }) => path.endsWith("absént.scss")));
    assert.ok(probes.some(({ path }) => path.endsWith("absént")));
    for (const { options } of probes) assert.equal(options?.throwIfNoEntry, false);
  } finally {
    fs.statSync = stat;
    syncBuiltinESMExports();
  }

  if (process.platform === "win32") {
    // Use real Windows path operations and simulate an isolated UNC share.
    // No network access or SMB server is needed.
    const share = "\\\\server\\theme\\";
    const main = share + "entry.scss";
    const files = new Map([
      [main, '@use "sibling"; @use "../../sibling" as other; @use "/sibling" as rooted;'],
      [share + "_sibling.scss", rule],
    ]);
    const { readFileSync, readdirSync, statSync, lstatSync } = fs;
    const { native } = fs.realpathSync;
    const listed = [];
    fs.realpathSync.native = resolve;
    function lookup(path) {
      const key = resolve(path);
      if (!key.startsWith(share)) return files.get(key);
      const match = [...files.keys()].find((name) => name.toLowerCase() === key.toLowerCase());
      return files.get(match);
    }
    fs.readFileSync = (path) => Buffer.from(lookup(path));
    fs.statSync = (path) => lookup(path) !== undefined ? { isFile: () => true } : undefined;
    fs.lstatSync = () => ({ isSymbolicLink: () => false });
    fs.readdirSync = (dir, options) => {
      const names = [...files.keys()].filter((name) => dirname(name) === resolve(dir))
        .map((name) => basename(name));
      if (!options?.withFileTypes) return names;
      listed.push(resolve(dir));
      return names.map((name) => ({ name, isFile: () => true }));
    };
    syncBuiltinESMExports();
    try {
      assert.equal(wasm.compile(main).css, rule);
      assert.deepEqual(listed, [share]);
      files.set(toNamespacedPath(main), files.get(main));
      assert.equal(wasm.compile(toNamespacedPath(main)).css, rule);

      // An SMB server may permit reads but deny final-path lookup. The
      // lexical entry must still own relative imports, even with a cwd match.
      files.set(main, '@use "sibling";');
      files.set(join(cwd, "_sibling.scss"), '@error "wrong sibling";');
      fs.realpathSync.native = denyAccess;
      assert.equal(wasm.compile(main).css, rule);
      assert.deepEqual(listed, [share, share, share]);
      files.set(main, '@use "item"; @use "Item" as other;');
      files.set(share + "_Item.scss", rule);
      assert.equal(wasm.compile(main).css, rule);
      files.set(main, '@use "sibling";');
      const listFiles = fs.readdirSync;
      fs.readdirSync = denyAccess;
      syncBuiltinESMExports();
      assert.equal(wasm.compile(main).css, rule);
      fs.readdirSync = listFiles;
      syncBuiltinESMExports();
      fs.realpathSync.native = resolve;

      files.set(share + "_index.scss", rule);
      files.set(main, '@use "." as root;');
      assert.equal(wasm.compile(main).css, rule);

      // Simulate two distinct NTFS directories differing only in case.
      process.chdir(real);
      files.set(join(real, "entry.scss"), '@error "wrong directory";');
      files.set(join(root, "real", "entry.scss"), rule);
      const relative = join("..", "real", "entry.scss");
      const result = wasm.compile(relative, { sourceMap: true });
      assert.equal(result.css, rule);
      assert.deepEqual(result.sourceMap.sources, [relative]);
    } finally {
      process.chdir(cwd);
      Object.assign(fs, { readFileSync, readdirSync, statSync, lstatSync });
      fs.realpathSync.native = native;
      syncBuiltinESMExports();
    }

    // Keep the drive spelling (including subst drives) for long names too.
    const deep = join(alias, "long".repeat(40), "path".repeat(40));
    mkdirSync(deep, { recursive: true });
    writeFileSync(join(deep, "entry.scss"), '@use "local";');
    writeFileSync(join(deep, "_local.scss"), rule);
    const result = wasm.compile(join(deep, "entry.scss"), { sourceMap: true });
    assert.equal(result.css, rule);
    assert.ok(result.sourceMap.sources[0].includes(root.slice(0, 2).toUpperCase()));
    assert.match(result.sourceMap.sources[0], /Alias[/\\]/);
  } else {
    // A file symlink needs privileges on Windows. Test both a symlinked
    // entry and a symlinked partial whose relative dependency sits by the link.
    const link = join(root, "_link.scss");
    writeFileSync(join(real, "_target.scss"), '@use "sibling";');
    symlinkSync(join(real, "_target.scss"), link);
    writeFileSync(join(root, "_sibling.scss"), rule);
    writeFileSync(entry, '@use "link";');
    for (const engine of engines) {
      assert.equal(engine.compile(link).css, rule);
      assert.equal(engine.compile(entry).css, rule);
    }
    writeFileSync(join(real, "_target.scss"), '@error "bad link";');
    for (const engine of engines) {
      assert.throws(() => engine.compile(entry), /bad link[\s\S]*_link\.scss/);
    }
  }
} finally {
  rmSync(root, { recursive: true, force: true });
}
console.log("filesystem paths ok", engines.map((engine) => engine.implementation));

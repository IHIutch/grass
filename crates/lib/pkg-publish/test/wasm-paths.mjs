import assert from "node:assert/strict";
import fs, { existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { tmpdir } from "node:os";
import { join, parse } from "node:path";

const installed = await import("../index.js");
process.env.GRASS_FORCE_WASM = "1";
const wasm = await import("../index.js?paths");
assert.equal(wasm.implementation, "wasm");
const engines = installed.implementation === "native" ? [installed, wasm] : [wasm];

// Same fixtures and expectations as Dart Sass 1.101.0. Compare the native
// wrapper too whenever the package has an addon for this host.
const root = mkdtempSync(join(tmpdir(), "grass-paths-"));
const real = join(root, "Real");
const alias = join(root, "Alias");
const linkType = process.platform === "win32" ? "junction" : "dir";
const entry = join(root, "main.scss");
const rule = ".item {\n  x: 1;\n}";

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
    writeFileSync("bad.scss", '@error "relative";');
    for (const engine of engines) {
      const result = engine.compile("_Item.scss", { sourceMap: true });
      assert.deepEqual(result.sourceMap.sources, ["_Item.scss"]);
      assert.throws(() => engine.compile("bad.scss"), (err) =>
        err.message.includes("bad.scss") && !err.message.includes("Real"));
    }

    // CI supplies a disposable subst drive. Its working directory is now
    // Real, so listing S: instead of S:/ would miss the sibling.
    if (process.platform === "win32" && process.argv.includes("--drive-root")) {
      const drive = parse(root).root;
      writeFileSync(join(drive, "_sibling.scss"), rule, { flag: "wx" });
      const main = join(drive, "main.scss");
      writeFileSync(main, '@use "sibling"; @use "../sibling" as other;', { flag: "wx" });
      for (const engine of engines) assert.equal(engine.compile(main).css, rule);
    }
  } finally {
    process.chdir(cwd);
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

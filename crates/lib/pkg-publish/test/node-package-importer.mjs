import assert from "assert";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "fs";
import { spawnSync } from "child_process";
import { tmpdir } from "os";
import { dirname, join } from "path";
import { fileURLToPath, pathToFileURL } from "url";
import * as grass from "../index.js";

function writePackage(root, name, manifest, files) {
  const packageRoot = join(root, "node_modules", name);
  mkdirSync(packageRoot, { recursive: true });
  writeFileSync(join(packageRoot, "package.json"), JSON.stringify({ name, ...manifest }));
  for (const [file, contents] of Object.entries(files)) {
    const path = join(packageRoot, file);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, contents);
  }
  return packageRoot;
}

function referenceCss(entry) {
  const result = spawnSync("npx", ["-y", "sass@1.101.0", "--pkg-importer=node", entry], {
    encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr);
  // dart-sass's CLI terminates stdout with a newline; its JS API does not return one
  // (`compile(...).css` ends at the closing brace). We compare this CLI stdout against
  // grass's *JS API* result, so strip exactly one trailing newline to compare like for
  // like. grass matches both contracts: its CLI emits the newline, its JS API does not.
  return result.stdout.replace(/\n$/, "");
}

const hasNative = grass.implementation === "native";

if (!hasNative) {
  assert.throws(
    () => grass.compileString("a { color: red; }", {
      importers: [new grass.NodePackageImporter(process.cwd())],
    }),
    /native binding/,
  );
  console.log("node-package-importer wasm-fallback ok");
} else {
  const root = mkdtempSync(join(tmpdir(), "grass-node-package-importer-"));
  try {
  const exportsEntry = join(root, "exports-entry.scss");
  writeFileSync(exportsEntry, '@use "pkg:theme" as theme; a { color: theme.$color; }\n');
  writePackage(root, "theme", {
    exports: {
      ".": { sass: "./src/index.scss", default: "./src/default.js" },
      "./colors.scss": { sass: "./src/_colors.scss" },
    },
  }, {
    "src/index.scss": "$color: red;\n",
    "src/_colors.scss": "$color: blue;\n",
    "src/default.js": "not Sass",
  });

  // F-307(1): the Node entrypoint accepts the helper and resolves an exports sass condition.
  const importer = new grass.NodePackageImporter(root);
  const exportsResult = grass.compile(exportsEntry, { importers: [importer] });
  assert.equal(exportsResult.css, referenceCss(exportsEntry));

  // F-307(2): package subpaths use package entrypoints, while Sass resolves the partial.
  const subpathEntry = join(root, "subpath-entry.scss");
  writeFileSync(subpathEntry, '@use "pkg:theme/colors" as colors; a { color: colors.$color; }\n');
  const subpathResult = grass.compile(subpathEntry, { importers: [importer] });
  assert.equal(subpathResult.css, referenceCss(subpathEntry));

  // F-307(1): scoped package names use the complete @scope/name package key.
  writePackage(root, "@org/theme", { sass: "./theme.scss" }, {
    "theme.scss": ".scoped { color: orange; }\n",
  });
  const scopedResult = grass.compileString('@use "pkg:@org/theme" as scoped;', {
    importers: [importer],
  });
  assert.equal(scopedResult.css, ".scoped {\n  color: orange;\n}");

  // Root manifest fallback checks sass before style when exports is absent.
  const fallbackRoot = join(root, "fallback");
  mkdirSync(fallbackRoot, { recursive: true });
  const fallbackEntry = join(fallbackRoot, "entry.scss");
  writeFileSync(fallbackEntry, '@use "pkg:fallback-theme" as fallback;\n');
  writePackage(fallbackRoot, "fallback-theme", {
    sass: "./fallback.scss",
    style: "./style.scss",
  }, {
    "fallback.scss": ".fallback { color: red; }\n",
    "style.scss": ".style { color: blue; }\n",
  });
  const fallbackResult = grass.compile(fallbackEntry, { importers: [new grass.NodePackageImporter(fallbackRoot)] });
  assert.equal(fallbackResult.css, referenceCss(fallbackEntry));

  // Sass 1.101.0: @import selects an existing import-only sibling declared by
  // a package sass/style/exports target, while @use keeps the normal target.
  const importOnlyRoot = join(root, "import-only");
  mkdirSync(importOnlyRoot, { recursive: true });
  const importOnlyEntry = join(importOnlyRoot, "entry.scss");
  writeFileSync(importOnlyEntry, '@import "pkg:import-only-theme";\n');
  writePackage(importOnlyRoot, "import-only-theme", { sass: "./src/theme.scss" }, {
    "src/theme.scss": ".normal { color: red; }\n",
    "src/theme.import.scss": ".import-only { color: blue; }\n",
  });
  const importOnlyResult = grass.compile(importOnlyEntry, {
    importers: [new grass.NodePackageImporter(importOnlyRoot)],
  });
  assert.equal(importOnlyResult.css, referenceCss(importOnlyEntry));

  // F-307(3): an explicit entryPointDirectory controls the node_modules search parent.
  const explicitRoot = join(root, "explicit");
  mkdirSync(explicitRoot, { recursive: true });
  writePackage(explicitRoot, "explicit-theme", { sass: "./theme.scss" }, {
    "theme.scss": ".explicit { color: green; }\n",
  });
  const explicitResult = grass.compileString('@use "pkg:explicit-theme" as explicit;', {
    importers: [new grass.NodePackageImporter(explicitRoot)],
  });
  assert.equal(explicitResult.css, ".explicit {\n  color: green;\n}");

  // F-307(4): a preceding FileImporter wins at its supplied array position.
  const virtualFile = join(root, "virtual.scss");
  writeFileSync(virtualFile, ".preceding { color: purple; }\n");
  const precedingResult = grass.compileString('@use "pkg:theme" as theme;', {
    importers: [
      { findFileUrl(url) { return url === "pkg:theme" ? pathToFileURL(virtualFile).href : null; } },
      importer,
    ],
  });
  assert.equal(precedingResult.css, ".preceding {\n  color: purple;\n}");

  // compileString also exercises the native importer adapter directly, not just compile.
  const compileStringRoot = join(root, "compile-string");
  mkdirSync(compileStringRoot, { recursive: true });
  writePackage(compileStringRoot, "cs-theme", { sass: "./theme.scss" }, {
    "theme.scss": ".cs { color: teal; }\n",
  });
  const compileStringResult = grass.compileString('@use "pkg:cs-theme" as cs;', {
    importers: [new grass.NodePackageImporter(compileStringRoot)],
  });
  assert.equal(compileStringResult.css, ".cs {\n  color: teal;\n}");

  // Repeated compiles with the SAME importer must see package.json edits made
  // BETWEEN compiles: a per-compilation cache must not survive past its compile.
  const mutableRoot = join(root, "mutable");
  mkdirSync(mutableRoot, { recursive: true });
  const mutableEntry = join(mutableRoot, "entry.scss");
  writeFileSync(mutableEntry, '@use "pkg:mutable-theme" as m; a { color: m.$color; }\n');
  writePackage(mutableRoot, "mutable-theme", { sass: "./a.scss" }, {
    "a.scss": "$color: red;\n",
    "b.scss": "$color: blue;\n",
  });
  const mutableImporter = new grass.NodePackageImporter(mutableRoot);
  const mutableFirst = grass.compile(mutableEntry, { importers: [mutableImporter] });
  assert.equal(mutableFirst.css, "a {\n  color: red;\n}");
  writeFileSync(
    join(mutableRoot, "node_modules", "mutable-theme", "package.json"),
    JSON.stringify({ name: "mutable-theme", sass: "./b.scss" })
  );
  const mutableSecond = grass.compile(mutableEntry, { importers: [mutableImporter] });
  assert.equal(mutableSecond.css, "a {\n  color: blue;\n}");

  // Nested node_modules: the closer package directory shadows an ancestor's,
  // and each root's manifest must stay isolated from the other's cache entry.
  const shadowRoot = join(root, "shadow");
  const shadowNested = join(shadowRoot, "nested");
  mkdirSync(shadowNested, { recursive: true });
  writePackage(shadowRoot, "shadow-theme", { sass: "./outer.scss" }, {
    "outer.scss": ".outer { color: black; }\n",
  });
  writePackage(shadowNested, "shadow-theme", { sass: "./inner.scss" }, {
    "inner.scss": ".inner { color: white; }\n",
  });
  const shadowEntry = join(shadowNested, "entry.scss");
  writeFileSync(shadowEntry, '@use "pkg:shadow-theme" as shadow;\n');
  const shadowResult = grass.compile(shadowEntry, {
    importers: [new grass.NodePackageImporter(shadowNested)],
  });
  assert.equal(shadowResult.css, referenceCss(shadowEntry));
  assert.ok(shadowResult.css.includes(".inner"));

  // Both roots must resolve independently even within one compilation.
  const combinedEntry = join(shadowRoot, "combined.scss");
  writeFileSync(combinedEntry, '@use "pkg:shadow-theme" as outer; @use "nested/entry";\n');
  const combined = grass.compile(combinedEntry, {
    importers: [new grass.NodePackageImporter(shadowRoot)],
  });
  assert.equal(combined.css, referenceCss(combinedEntry));
  assert.ok(combined.css.includes(".outer") && combined.css.includes(".inner"));

  // F-307(5): missing packages and blocked exports decline into Sass's normal error;
  // malformed package metadata is surfaced from the Node resolver.
  assert.throws(
    () => grass.compileString('@use "pkg:does-not-exist" as missing;', { importers: [importer] }),
    /Can't find stylesheet to import/,
  );
  const blockedRoot = join(root, "blocked");
  mkdirSync(blockedRoot, { recursive: true });
  writePackage(blockedRoot, "blocked-theme", { exports: { ".": { sass: "./index.scss" } } }, {
    "index.scss": "$color: red;\n",
  });
  assert.throws(
    () => grass.compileString('@use "pkg:blocked-theme/private" as blocked;', {
      importers: [new grass.NodePackageImporter(blockedRoot)],
    }),
    /Can't find stylesheet to import/,
  );
  const invalidRoot = join(root, "invalid");
  mkdirSync(join(invalidRoot, "node_modules/invalid-theme"), { recursive: true });
  writeFileSync(join(invalidRoot, "node_modules/invalid-theme/package.json"), "{ invalid json");
  const invalidImporter = new grass.NodePackageImporter(invalidRoot);
  assert.throws(
    () => grass.compileString('@use "pkg:invalid-theme" as invalid;', { importers: [invalidImporter] }),
    /Unexpected token|JSON|parse/,
  );
  // A parse exception must never be cached: a corrected recompile with the
  // SAME importer succeeds once the manifest is fixed.
  writeFileSync(
    join(invalidRoot, "node_modules", "invalid-theme", "package.json"),
    JSON.stringify({ name: "invalid-theme", sass: "./fixed.scss" })
  );
  writeFileSync(join(invalidRoot, "node_modules", "invalid-theme", "fixed.scss"), ".fixed { color: aqua; }\n");
  const correctedResult = grass.compileString('@use "pkg:invalid-theme" as invalid;', {
    importers: [invalidImporter],
  });
  assert.equal(correctedResult.css, ".fixed {\n  color: aqua;\n}");

  // F-307(8): sync and current callback-based async entrypoints use the same adapter.
  const asyncResult = await grass.compileStringAsync('@use "pkg:theme" as theme; a { color: theme.$color; }', {
    importers: [importer],
  });
  assert.equal(asyncResult.css, "a {\n  color: red;\n}");
  const asyncFileResult = await grass.compileAsync(exportsEntry, { importers: [importer] });
  assert.equal(asyncFileResult.css, exportsResult.css);

  // Direct findFileUrl calls stay fresh across manifest edits: no caching on
  // the public method itself, only inside the built-in per-compilation adapter.
  const directRoot = join(root, "direct-fresh");
  mkdirSync(directRoot, { recursive: true });
  writePackage(directRoot, "direct-theme", { sass: "./one.scss" }, { "one.scss": "" });
  const directImporter = new grass.NodePackageImporter(directRoot);
  const directFirstUrl = directImporter.findFileUrl("pkg:direct-theme");
  assert.ok(directFirstUrl.endsWith("one.scss"));
  writeFileSync(
    join(directRoot, "node_modules", "direct-theme", "package.json"),
    JSON.stringify({ name: "direct-theme", sass: "./two.scss" })
  );
  writeFileSync(join(directRoot, "node_modules", "direct-theme", "two.scss"), "");
  const directSecondUrl = directImporter.findFileUrl("pkg:direct-theme");
  assert.ok(directSecondUrl.endsWith("two.scss"));

  // Subclass override: the receiver and exactly two arguments must reach the
  // overridden implementation, and overriding must bypass the built-in
  // adapter's cache for that importer (never silently redefine override semantics).
  const overrideRoot = join(root, "override");
  mkdirSync(overrideRoot, { recursive: true });
  writePackage(overrideRoot, "override-theme", { sass: "./theme.scss" }, {
    "theme.scss": ".override { color: navy; }\n",
  });
  const overrideEntry = join(overrideRoot, "entry.scss");
  writeFileSync(join(overrideRoot, "_ordinary.scss"), ".ordinary { color: blue; }\n");
  writeFileSync(overrideEntry, '@use "pkg:override-theme" as o; @import "ordinary";\n');
  const mixedCss = referenceCss(overrideEntry);
  const builtin = grass.NodePackageImporter.prototype.findFileUrl;
  for (const compile of [grass.compile, grass.compileAsync]) {
    const calls = [];
    const before = { findFileUrl(url) { calls.push("before " + url); return null; } };
    const after = { findFileUrl(url) { calls.push("after " + url); return null; } };
    let expected;
    async function check(instance, overridden) {
      expected = instance;
      calls.length = 0;
      const result = await compile(overrideEntry, { quiet: true, importers: [before, instance, after] });
      assert.equal(result.css, mixedCss);
      assert.deepStrictEqual(calls, [
        "before pkg:override-theme",
        ...(overridden ? ["override pkg:override-theme"] : []),
        "before ordinary",
        ...(overridden ? ["override ordinary"] : []),
        "after ordinary",
      ]);
    }
    function override(url, context) {
      assert.strictEqual(this, expected);
      assert.equal(arguments.length, 2);
      assert.equal(context.fromImport, url === "ordinary");
      assert.equal(context.containingUrl, overrideEntry);
      calls.push("override " + url);
      return builtin.call(this, url, context);
    }
    class OverriddenImporter extends grass.NodePackageImporter {
      findFileUrl(...args) { return override.apply(this, args); }
    }
    await check(new OverriddenImporter(overrideRoot), true);
    const instance = new grass.NodePackageImporter(overrideRoot);
    await check(instance, false);
    instance.findFileUrl = override;
    await check(instance, true);
    delete instance.findFileUrl;

    // Even when a getter returns the original method, accessing it is
    // observable. Neither classification nor skipping may change its count.
    let reads = 0;
    Object.defineProperty(instance, "findFileUrl", {
      get() { reads++; return builtin; }, configurable: true,
    });
    await check(instance, false);
    assert.equal(reads, 2);
    delete instance.findFileUrl;
    const proxy = new Proxy(instance, {
      get(target, key, receiver) {
        return key === "findFileUrl" ? override : Reflect.get(target, key, receiver);
      },
    });
    await check(proxy, true);

    // An earlier callback can change a previously unmodified importer after
    // lowering. A package-only filter must stop applying immediately.
    before.findFileUrl = (url) => {
      calls.push("before " + url);
      instance.findFileUrl = override;
      return null;
    };
    await check(instance, true);
    delete instance.findFileUrl;
    before.findFileUrl = (url) => {
      calls.push("before " + url);
      grass.NodePackageImporter.prototype.findFileUrl = override;
      return null;
    };
    try {
      await check(instance, true);
    } finally {
      grass.NodePackageImporter.prototype.findFileUrl = builtin;
    }
  }

  // Hold the JS turn long enough for the worker to reach the import. The
  // pending callback must see the override installed before we yield.
  const late = new grass.NodePackageImporter(root);
  const pending = grass.compileStringAsync('@use "late";', { importers: [late] });
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
  let lateCalls = 0;
  late.findFileUrl = function (url, context) {
    lateCalls++;
    assert.strictEqual(this, late);
    assert.equal(arguments.length, 2);
    assert.equal(url, "late");
    assert.equal(context.fromImport, false);
    return pathToFileURL(virtualFile).href;
  };
  assert.equal((await pending).css, precedingResult.css);
  assert.equal(lateCalls, 1);

  // Building the context can itself install the override for this request.
  for (const compile of [grass.compileString, grass.compileStringAsync]) {
    const instance = new grass.NodePackageImporter(root);
    const calls = [];
    assert.equal(Object.getOwnPropertyDescriptor(Object.prototype, "fromImport"), undefined);
    try {
      Object.defineProperty(Object.prototype, "fromImport", {
        configurable: true,
        set(value) {
          const context = this;
          Object.defineProperty(context, "fromImport", { value });
          instance.findFileUrl = function (url, received) {
            assert.strictEqual(this, instance);
            assert.strictEqual(received, context);
            assert.equal(arguments.length, 2);
            calls.push(url);
            return pathToFileURL(virtualFile).href;
          };
        },
      });
      const result = await compile('@use "during-context";', { importers: [instance] });
      assert.equal(result.css, precedingResult.css);
      assert.deepStrictEqual(calls, ["during-context"]);
    } finally {
      delete Object.prototype.fromImport;
    }
  }

  // Concurrent Promise.all compiles sharing ONE importer instance must resolve
  // each compile's own base directory independently: no cross-compile cache
  // may leak between compiles in flight together, even for the SAME package
  // name resolved from two different roots. (compileString's `url` option is
  // used verbatim as containingUrl for the entry's own loads — the one
  // documented way to give two concurrent compiles distinct per-compile base
  // directories through a single shared importer instance.)
  const concurrentRoot = join(root, "concurrent");
  const concurrentA = join(concurrentRoot, "a");
  const concurrentB = join(concurrentRoot, "b");
  mkdirSync(concurrentA, { recursive: true });
  mkdirSync(concurrentB, { recursive: true });
  writePackage(concurrentA, "concurrent-theme", { sass: "./theme.scss" }, { "theme.scss": "$color: red;\n" });
  writePackage(concurrentB, "concurrent-theme", { sass: "./theme.scss" }, { "theme.scss": "$color: blue;\n" });
  const concurrentImporter = new grass.NodePackageImporter(concurrentRoot);
  const concurrentSource = '@use "pkg:concurrent-theme" as c; a { color: c.$color; }';
  const [concurrentResultA, concurrentResultB] = await Promise.all([
    grass.compileStringAsync(concurrentSource, {
      importers: [concurrentImporter],
      url: pathToFileURL(join(concurrentA, "entry.scss")).href,
    }),
    grass.compileStringAsync(concurrentSource, {
      importers: [concurrentImporter],
      url: pathToFileURL(join(concurrentB, "entry.scss")).href,
    }),
  ]);
  assert.equal(concurrentResultA.css, "a {\n  color: red;\n}");
  assert.equal(concurrentResultB.css, "a {\n  color: blue;\n}");

  // F-307(6): Node resolution is absent from browser and Workers bundles.
  const browser = await import("../browser.js");
  const workers = await import("../workers.js");
  assert.equal("NodePackageImporter" in browser, false);
  assert.equal("NodePackageImporter" in workers, false);

  // The helper returns an absolute file URL for the existing FileImporter bridge.
  assert.equal(importer.findFileUrl("theme:other"), null);
  assert.equal(importer.findFileUrl("pkg:theme").startsWith("file:///"), true);
  assert.equal(importer.findFileUrl("pkg:theme/colors").startsWith("file:///"), true);
  assert.equal(importer.findFileUrl("pkg:theme/unknown"), null);

  console.log("node package importer ok");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

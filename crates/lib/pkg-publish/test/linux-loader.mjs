// Run in an isolated process so we can exercise Linux selection and failure
// diagnostics without loading an addon or depending on the host libc.
import assert from "node:assert/strict";
import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

delete process.env.GRASS_FORCE_WASM;
Object.defineProperty(process, "platform", { value: "linux" });
Object.defineProperty(process, "arch", { value: "x64" });
const { readFileSync, existsSync } = fs;
let maps;
let reports = 0;
fs.readFileSync = (path, ...args) => {
  if (path === "/proc/self/maps") {
    if (maps === null) throw new Error("procfs unavailable");
    return maps;
  }
  if (path === "/usr/bin/ldd") return "unrelated compatibility loader";
  return readFileSync(path, ...args);
};
fs.existsSync = (path) => path.endsWith(".node") ? false : existsSync(path);
syncBuiltinESMExports();
process.report.getReport = () => {
  reports++;
  if (maps === null) throw new Error("reports disabled");
  return { header: { glibcVersionRuntime: "2.39" } };
};

async function check(name, libraries, reason, expectedReports) {
  maps = libraries;
  reports = 0;
  const grass = await import(`../index.js?${name}`);
  assert.equal(grass.implementation, "wasm");
  assert.throws(() => grass.compileString("", { functions: {} }), reason);
  assert.equal(reports, expectedReports);
}

await check("glibc", "/usr/lib/libc.so.6\n", /linux-x64-gnu/, 0);
await check("older", "/lib/libc-2.31.so\n", /linux-x64-gnu/, 0);
await check("alpine", "/lib/ld-musl-x86_64.so.1\n", /linux-x64-musl/, 0);
await check("ambiguous", "/lib/ld-musl-x86_64.so.1\n/lib/libc.so.6\n", /linux-x64-gnu/, 1);
await check("restricted", null, /could not determine whether Linux uses glibc or musl/, 1);

// An installed but unusable binary should expose the loader error as
// well as the platform. Never replace an actual addon in the package.
fs.existsSync = existsSync;
syncBuiltinESMExports();
maps = "/usr/lib/libc.so.6\n";
reports = 0;
const temp = fs.mkdtempSync(join(tmpdir(), "grass-loader-"));
try {
  const wrapper = join(temp, "index.mjs");
  fs.copyFileSync(new URL("../index.js", import.meta.url), wrapper);
  fs.writeFileSync(join(temp, "grass.linux-x64-gnu.node"), "invalid addon");
  const grass = await import(pathToFileURL(wrapper).href);
  assert.equal(grass.implementation, "wasm");
  assert.throws(() => grass.compileString("", { functions: {} }),
    /grass\.linux-x64-gnu\.node failed to load: .+/);
  assert.equal(reports, 0);
} finally {
  fs.rmSync(temp, { recursive: true, force: true });
}
console.log("Linux loader ok");

// Run in an isolated process so we can exercise Linux selection and failure
// diagnostics without loading an addon or depending on the host libc.
import assert from "node:assert/strict";
import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";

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
console.log("Linux loader ok");

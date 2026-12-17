import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { checkTablerRule } from "./compressed-rules.mjs";

const script = fileURLToPath(new URL("./compressed.mjs", import.meta.url));

test("Tabler checks the full transparent rule independently of earlier differences", () => {
  const expected = Buffer.from("a{x:y}.bg-pattern-transparent{color:red}");
  const actual = Buffer.from("a{x:z}.bg-pattern-transparent{color:red}");
  checkTablerRule(actual, expected);
  for (const change of ["transparent", "red"]) {
    const changed = Buffer.from(actual.toString().replace(change, change.toUpperCase()));
    assert.throws(() => checkTablerRule(changed, expected), /bg-pattern-transparent/);
  }
  assert.throws(() => checkTablerRule(actual, Buffer.from("a{x:y}")), /Dart Sass/);
});

test("unknown projects report a setup error", () => {
  const result = spawnSync(process.execPath, [script, "unknown"], { encoding: "utf8" });
  assert.equal(result.status, 2);
  assert.match(result.stderr, /Unknown project unknown/);
});

test("an unusable temporary directory reports a setup error", () => {
  const result = spawnSync(process.execPath, [script, "tabler"], {
    encoding: "utf8",
    env: { ...process.env, TMPDIR: script, TMP: script, TEMP: script },
  });
  assert.equal(result.status, 2);
  assert.match(result.stderr, /tabler ERROR/);
});

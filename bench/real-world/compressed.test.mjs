import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import test from "node:test";

const script = fileURLToPath(new URL("./compressed.mjs", import.meta.url));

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

import assert from "node:assert/strict";
import test from "node:test";
import { watchCounts } from "./watch-counts.mjs";

const compile = "grass-watch-compile\n";
const end = "grass-watch-batch-end\n";
const leaf = phase => `DEBUG: grass-phase-${phase}\n`;

test("late rescans and delayed output stay with the leaf the batch read", () => {
  const startup = compile + leaf("ready") + compile + end;
  const delayed = startup + compile + leaf("ready") + end + compile + leaf("edit") + compile;
  const partial = watchCounts(delayed);
  assert.equal(partial.inProgress, true);
  assert.equal(partial.completed.has("edit"), false);
  const counts = watchCounts(delayed + end + compile + leaf("error") + end);
  assert.equal(counts.inProgress, false);
  assert.equal(counts.postReadinessCompiles, 1);
  assert.deepEqual(Object.fromEntries(counts.completed), { ready: 2, edit: 2, error: 1 });
});

test("every nonempty prefix of a late final batch stays pending until its last byte", () => {
  const batch = compile + leaf("afterRepair") + end;
  for (let split = 1; split < batch.length; split++) {
    assert.equal(watchCounts(batch + batch.slice(0, split)).inProgress, true, "split at " + split);
  }
  const counts = watchCounts(batch + batch);
  assert.equal(counts.inProgress, false);
  assert.equal(counts.completed.get("afterRepair"), 2);
});

test("mixed or absent phase markers cannot silently change the counts", () => {
  assert.throws(() => watchCounts(compile + leaf("edit") + compile + leaf("error") + end), /Ambiguous/);
  assert.throws(() => watchCounts(compile + end), /Ambiguous/);
  assert.throws(() => watchCounts(leaf("ready")), /GRASS_BENCH_STARTUP/);
});

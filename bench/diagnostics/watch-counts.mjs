// The watcher completes the first batch before printing the readiness
// banner. Later batches can still see the initial leaf. Group by what the
// compiler read, independently of when Node receives the diagnostic lines.
export function watchCounts(stderr) {
  const batches = stderr.split("grass-watch-batch-end\n");
  const pending = batches.pop();
  // Even the first byte of a split marker belongs to the next batch.
  const inProgress = pending.length > 0;
  if (!batches.length && !pending.includes("grass-watch-compile") && pending.includes("DEBUG: grass-phase-ready")) {
    throw new Error("Missing watch markers. Build with GRASS_BENCH_STARTUP=1");
  }
  const completed = new Map();
  let postReadinessCompiles = 0;
  for (const batch of batches) {
    const calls = batch.split("grass-watch-compile\n").length - 1;
    const phases = new Set(Array.from(batch.matchAll(/DEBUG: grass-phase-(\w+)/g), match => match[1]));
    if (!calls || phases.size !== 1) throw new Error("Ambiguous watch batch:\n" + batch);
    const [phase] = phases;
    if (phase === "ready" && completed.has(phase)) postReadinessCompiles += calls;
    else completed.set(phase, (completed.get(phase) ?? 0) + calls);
  }
  return { completed, postReadinessCompiles, inProgress };
}

// The watcher completes the first batch before printing the readiness
// banner. Later batches can still see the initial leaf. Group by what the
// compiler read, independently of when Node receives the diagnostic lines.
export function watchCounts(stderr) {
  const batches = stderr.split("grass-watch-batch-end\n");
  const pending = batches.pop();
  const inProgress = pending.includes("grass-watch-compile");
  if (!batches.length && !inProgress && pending.includes("DEBUG: grass-phase-ready")) {
    throw new Error("Missing watch markers. Build with GRASS_BENCH_STARTUP=1");
  }
  const completed = new Map();
  let afterBanner = 0;
  for (const batch of batches) {
    const calls = batch.split("grass-watch-compile\n").length - 1;
    const phases = new Set(Array.from(batch.matchAll(/DEBUG: grass-phase-(\w+)/g), match => match[1]));
    if (!calls || phases.size !== 1) throw new Error("Ambiguous watch batch:\n" + batch);
    const [phase] = phases;
    if (phase === "ready" && completed.has(phase)) afterBanner += calls;
    else completed.set(phase, (completed.get(phase) ?? 0) + calls);
  }
  return { completed, afterBanner, inProgress };
}

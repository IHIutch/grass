import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { once } from "node:events";
import { realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { isMainThread, parentPort, Worker } from "node:worker_threads";

export function testShutdown(addon) {
  for (const shutdown of ["normal", "forced"]) {
    for (const scenario of ["control", "function", "importer"]) {
      // With one pool thread, a stranded compile also blocks host recovery.
      const result = spawnSync(
        process.execPath,
        [fileURLToPath(import.meta.url), addon, scenario, shutdown],
        {
          env: { ...process.env, UV_THREADPOOL_SIZE: "1" },
          timeout: 10000,
          killSignal: "SIGKILL",
          encoding: "utf8",
        },
      );
      const label = `${shutdown} ${scenario}`;
      assert.equal(result.status, 0,
        `${label}: ${result.error ?? result.signal}\n${result.stderr}`);
      assert.equal(result.stdout.trim(), "recovered", label);
      console.log(`shutdown: ${label} passed`);
    }
  }
}

// The outer suite must survive a child abort or a stuck libuv worker.
// Each child must print the recovery marker AND exit naturally.
if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [addon, kind, mode] = process.argv.slice(2);
  if (!kind) testShutdown(addon);
  else if (isMainThread) await runHost(addon, kind, mode);
  else await runWorker(addon, kind, mode);
}

async function runHost(addon, kind, mode) {
  const binding = createRequire(import.meta.url)(addon);
  const worker = new Worker(new URL(import.meta.url), { argv: [addon, kind, mode] });
  const exit = once(worker, "exit");
  const [message] = await once(worker, "message");
  if (mode === "forced") {
    assert.equal(message, "pending");
    await worker.terminate();
  } else {
    assert.equal(message, "completed");
  }
  assert.deepEqual(await exit, [mode === "forced" ? 1 : 0]);
  assert.match((await binding.compileStringAsync("a { b: c }", null)).css, /b: c/);
  console.log("recovered");
}

async function runWorker(addon, kind, mode) {
  const binding = createRequire(import.meta.url)(addon);
  let source = "a { b: 42 }";
  let options = null;
  if (kind === "function") {
    source = "a { b: answer() }";
    options = { functions: { "answer()": () => new binding.SassNumber(42) } };
  } else if (kind === "importer") {
    source = '@use "virtual";';
    options = { importers: [{
      canonicalize: () => "db:virtual",
      load: () => ({ contents: "a { b: 42 }", syntax: "scss" }),
    }] };
  }
  const pending = binding.compileStringAsync(source, options);
  if (mode === "forced") {
    // Keep JS from delivering any queued callbacks or settling the compile.
    const gate = new Int32Array(new SharedArrayBuffer(4));
    Atomics.wait(gate, 0, 0, 100);
    parentPort.postMessage("pending");
    Atomics.wait(gate, 0, 0);
  }
  assert.match((await pending).css, /b: 42/);
  parentPort.postMessage("completed");
}

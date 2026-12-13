// Keep each revision in its own long-lived Node process. Only time compile().
import { createRequire } from "node:module";
import { sha256 } from "./build.mjs";

const binding = createRequire(import.meta.url)(process.argv[2]);
if (!binding.SassNumber) throw new Error("Expected a native Grass addon");
process.on("message", ({ entry, paths }) => {
  const start = performance.now();
  const { css } = binding.compile(entry, { loadPaths: paths, quiet: true });
  const nodeMs = performance.now() - start;
  process.send({ nodeMs, hash: sha256(css) });
});

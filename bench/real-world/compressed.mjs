// CLI-only parity check. Keep compressed results separate from the expanded
// timing baseline while the two compilers still differ on compressed CSS.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { checkTablerRule } from "./compressed-rules.mjs";
import { prepareProject } from "./fixtures.mjs";
import { DART_SASS } from "./measure.mjs";

const grass = process.env.GRASS_BINARY
  ? resolve(process.env.GRASS_BINARY)
  : fileURLToPath(new URL("../../target/release/grass", import.meta.url));

function checkProject(project) {
  const work = mkdtempSync(join(tmpdir(), "grass-compressed-"));
  try {
    const { repo, entry, paths } = prepareProject(project, work);
    const args = ["--style=compressed", "--no-source-map", "--quiet", ...paths.flatMap(p => ["-I", p]), entry];
    const opts = { cwd: repo, timeout: 180_000, maxBuffer: 64 * 1024 * 1024, stdio: "pipe" };
    const actual = execFileSync(grass, args, opts);
    const expected = execFileSync("npx", ["-y", "sass@" + DART_SASS, ...args], opts);
    if (project.name === "tabler") checkTablerRule(actual, expected);
    if (actual.equals(expected)) {
      console.log(project.name, "PASS", actual.length, "bytes");
    } else {
      let i = 0;
      while (i < actual.length && actual[i] === expected[i]) i++;
      console.log(project.name, "DIFF", `grass ${actual.length} bytes, Dart Sass ${expected.length} bytes, first difference at byte ${i}`);
      process.exitCode ||= 1;
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function main() {
  const { projects } = JSON.parse(readFileSync(new URL("./manifest.json", import.meta.url)));
  const filter = process.argv[2] ?? "all";
  const selected = projects.filter(p => filter === "all" || p.name === filter);
  if (!selected.length) throw new Error("Unknown project " + filter);

  for (const project of selected) {
    try {
      checkProject(project);
    } catch (error) {
      console.error(project.name, "ERROR", error.message);
      process.exitCode = 2;
    }
  }
}

try {
  main();
} catch (error) {
  console.error("ERROR", error.message);
  process.exitCode = 2;
}

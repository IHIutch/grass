import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const CACHE = resolve(process.env.CORPUS_CACHE || fileURLToPath(new URL(".cache", import.meta.url)));

function loadPaths(project, repo, prepDir) {
  return (project.loadPaths || []).map((p) => {
    if (p === "@node_modules") return join(repo, "node_modules");
    if (p === "@prep") return prepDir;
    return resolve(repo, p);
  });
}

function prepare(project, repo, prepDir) {
  mkdirSync(prepDir, { recursive: true });
  if (!project.prep) return;
  if (project.prep.content !== undefined) {
    writeFileSync(join(prepDir, project.prep.file), project.prep.content);
    return;
  }
  let content = readFileSync(resolve(repo, project.prep.from), "utf8");
  content = content.replace(/^---[\s\S]*?---\s*/m, "");
  const liquidValue = project.prep.liquidDefault || "";
  content = content.replace(/\{\{[\s\S]*?\}\}/g, liquidValue).replace(/\{%[\s\S]*?%\}/g, "");
  writeFileSync(join(prepDir, project.prep.file), content);
}

function ensureRepo(project, install) {
  mkdirSync(CACHE, { recursive: true });
  const repo = join(CACHE, project.name);
  if (!existsSync(join(repo, ".git"))) {
    const clone = spawnSync("git", ["clone", "--depth=1", "--no-tags", project.git, repo], { stdio: "ignore", timeout: 180000 });
    if (clone.status !== 0) throw new Error("shallow clone failed");
  }
  let head = spawnSync("git", ["rev-parse", "HEAD"], { cwd: repo, encoding: "utf8" }).stdout.trim();
  if (head !== project.commit) {
    const fetched = spawnSync("git", ["fetch", "--depth=1", "origin", project.commit], { cwd: repo, stdio: "ignore", timeout: 180000 });
    if (fetched.status !== 0) throw new Error(`pinned commit ${project.commit} unavailable`);
    const checked = spawnSync("git", ["checkout", "--detach", project.commit], { cwd: repo, stdio: "ignore" });
    if (checked.status !== 0) throw new Error("checkout of pinned commit failed");
    head = spawnSync("git", ["rev-parse", "HEAD"], { cwd: repo, encoding: "utf8" }).stdout.trim();
  }
  if (head !== project.commit) throw new Error(`checkout is ${head}, expected ${project.commit}`);
  const lock = existsSync(join(repo, "package-lock.json"));
  if (lock && install) {
    const npm = spawnSync("npm", ["ci", "--ignore-scripts", "--no-audit", "--no-fund"], { cwd: repo, stdio: "ignore", timeout: 180000 });
    if (npm.status !== 0) throw new Error("npm ci failed");
  }
  return repo;
}

export function prepareProject(project, work, install = true) {
  const repo = ensureRepo(project, install);
  const prep = join(work, "prep");
  prepare(project, repo, prep);
  const entry = project.entry.startsWith("@prep/") ? join(prep, project.entry.slice("@prep/".length)) : resolve(repo, project.entry);
  const paths = loadPaths(project, repo, prep);
  if (!existsSync(entry)) throw new Error(`entry not found: ${project.entry}`);
  return { repo, entry, paths };
}

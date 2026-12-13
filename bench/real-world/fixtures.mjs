import { exportRevision } from "./build.mjs";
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

function ensureRepo(project, cache) {
  mkdirSync(cache, { recursive: true });
  const repo = join(cache, project.name);
  const git = (...args) => spawnSync("git", args, { cwd: repo, stdio: "ignore", timeout: 180000 }).status === 0;
  if (!existsSync(join(repo, ".git"))) {
    mkdirSync(repo);
    if (!git("init", "-q") || !git("remote", "add", "origin", project.git)) {
      throw new Error("fixture cache initialization failed");
    }
  }
  if (!git("cat-file", "-e", project.commit + "^{commit}") &&
      !git("fetch", "--depth=1", "--no-tags", "origin", project.commit)) {
    throw new Error(`pinned commit ${project.commit} unavailable`);
  }
  // An interrupted first fetch can leave a repository with an unborn HEAD.
  // Materialize the local gate's checkout once, without resetting existing trees.
  if (!git("rev-parse", "--verify", "HEAD^{commit}") &&
      !git("checkout", "--detach", "--no-overwrite-ignore", project.commit)) {
    throw new Error("checkout of pinned commit failed");
  }
  return repo;
}

export function prepareProject(project, work, install = true, cache = CACHE) {
  mkdirSync(work, { recursive: true });
  const repo = join(work, "source");
  exportRevision(project.commit, repo, ensureRepo(project, cache));
  const lock = existsSync(join(repo, "package-lock.json"));
  if (lock && install) {
    const npm = spawnSync("npm", ["ci", "--ignore-scripts", "--no-audit", "--no-fund"], { cwd: repo, stdio: "ignore", timeout: 180000 });
    if (npm.status !== 0) throw new Error("npm ci failed");
  }
  const prep = join(work, "prep");
  prepare(project, repo, prep);
  const entry = project.entry.startsWith("@prep/") ? join(prep, project.entry.slice("@prep/".length)) : resolve(repo, project.entry);
  const paths = loadPaths(project, repo, prep);
  if (!existsSync(entry)) throw new Error(`entry not found: ${project.entry}`);
  return { repo, entry, paths };
}

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";

export function sha256(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

export function exportRevision(revision, dir, cwd) {
  mkdirSync(dir);
  const archive = resolve(dir, "source.tar");
  execFileSync("git", ["--no-replace-objects", "archive", "-o", archive, revision], { cwd });
  execFileSync("tar", ["-xf", archive, "-C", dir]);
  rmSync(archive);
}

// Separate source and target directories also isolate runs with CARGO_TARGET_DIR set.
export function build(ref, dir, native) {
  const revision = execFileSync("git", ["rev-parse", "--verify", "--end-of-options", ref + "^{commit}"],
    { encoding: "utf8" }).trim();
  console.error("Building", revision);
  exportRevision(revision, dir);
  const target = resolve(dir, "target");
  const rustc = execFileSync("rustc", ["-vV"], { cwd: dir, encoding: "utf8" }).trim();
  function compile(name, profile, filename) {
    execFileSync("cargo", ["build", "--locked", "-q", "-p", name, "--profile", profile, "--target-dir", target],
      { cwd: dir, stdio: "inherit" });
    const path = join(target, profile, filename);
    return { path, profile, hash: sha256(readFileSync(path)) };
  }
  const cli = compile("grass", "release", "grass");
  const result = { revision, rustc, cli };
  if (native) {
    const lib = compile("grass_napi", "release-napi", process.platform === "darwin" ?
      "libgrass_napi.dylib" : "libgrass_napi.so");
    const path = join(dir, "grass.node");
    copyFileSync(lib.path, path);
    result.node = { ...lib, path };
  }
  return result;
}

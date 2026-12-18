import { readFileSync, statSync, lstatSync, realpathSync, existsSync, readdirSync } from "fs";
import { resolve, dirname, basename, join, isAbsolute, relative, normalize, parse, sep } from "path";
import { pathToFileURL, fileURLToPath } from "url";
import { createRequire } from "module";

const __dirname = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);

// --- Native binding loader ---

let nativeBinding = null;
// Why the native addon is not in use, when it isn't. Included in WASM-fallback
// errors and in the GRASS_DEBUG log, so a fallback caused by an addon that
// cannot load (for example on an older glibc, #49) is diagnosable.
let nativeUnavailableReason = null;

function detectLinuxLibc() {
  // Inspect the libraries mapped into this Node process. An ldd installed
  // alongside a compatibility libc can describe a different runtime.
  try {
    const maps = readFileSync("/proc/self/maps", "utf8");
    const musl = /\/(?:ld-musl-|libc\.musl-)[^/\s]+\.so\.1$/m.test(maps);
    const glibc = /\/libc(?:\.so\.6|-\d+\.\d+\.so)$/m.test(maps);
    if (musl !== glibc) return musl ? "musl" : "gnu";
  } catch {}

  // Restricted procfs or an unfamiliar loader. Only pay for a diagnostic
  // report here, and tolerate runtimes where reports are disabled.
  try {
    const header = process.report?.getReport?.().header;
    if (header) return header.glibcVersionRuntime ? "gnu" : "musl";
  } catch {}
  return null;
}

function tryLoadNative() {
  if (!(Number(process.versions.napi) >= 8)) {
    nativeUnavailableReason = "the native addon requires Node-API 8 for Sass value type tags";
    return null;
  }
  const { platform, arch } = process;

  let suffix;
  switch (platform) {
    case "darwin":
      suffix = arch === "arm64" ? "darwin-arm64" : "darwin-x64";
      break;
    case "linux": {
      const libc = detectLinuxLibc();
      if (libc === null) {
        nativeUnavailableReason = "could not determine whether Linux uses glibc or musl";
        return null;
      }
      const cpu = arch === "arm64" || arch === "aarch64" ? "arm64" : "x64";
      suffix = `linux-${cpu}-${libc}`;
      break;
    }
    case "win32":
      suffix = "win32-x64-msvc";
      break;
    default:
      nativeUnavailableReason = `no prebuilt native addon for ${platform}-${arch}`;
      return null;
  }

  // Load bundled .node file from this package
  const nodePath = resolve(__dirname, `grass.${suffix}.node`);
  if (!existsSync(nodePath)) {
    nativeUnavailableReason = `no prebuilt native addon for ${suffix}`;
    return null;
  }
  try {
    return require(nodePath);
  } catch (error) {
    nativeUnavailableReason = `grass.${suffix}.node failed to load: ${error && error.message ? error.message : error}`;
    return null;
  }
}

if (process.env.GRASS_FORCE_WASM === "1") {
  nativeUnavailableReason = "GRASS_FORCE_WASM=1 is set";
} else {
  nativeBinding = tryLoadNative();
}

// Which engine this process compiles with: "native" (the bundled N-API
// addon) or "wasm" (the fallback). Check it to confirm a deployment is not
// silently running the slower fallback.
export const implementation = nativeBinding ? "native" : "wasm";

if (!nativeBinding && process.env.GRASS_DEBUG === "1") {
  console.error(`[ihiutch-grass] using the WASM fallback: ${nativeUnavailableReason}`);
}

// Value classes for `options.functions`/`options.importers` return values.
// Re-export the constructors that attach the native type tags checked on
// callback returns. Undefined on the WASM fallback,
// where `functions`/`importers` are unsupported (see assertWasmSupportsOptions).
export const SassNumber = nativeBinding ? nativeBinding.SassNumber : undefined;
export const SassString = nativeBinding ? nativeBinding.SassString : undefined;
export const SassList = nativeBinding ? nativeBinding.SassList : undefined;

// --- Node package importer ---

const sassFileExtension = /\.(?:scss|sass|css)$/i;

function packageSubpathCandidates(subpath) {
  const candidates = [subpath];
  const extensions = [".scss", ".sass", ".css"];
  const hasExtension = extensions.some((extension) => subpath.endsWith(extension));
  const slash = subpath.lastIndexOf("/");
  const parent = slash === -1 ? "" : subpath.slice(0, slash + 1);
  const leaf = slash === -1 ? subpath : subpath.slice(slash + 1);

  if (!hasExtension) {
    for (const extension of extensions) candidates.push(`${subpath}${extension}`);
    candidates.push(`${parent}${leaf}/index`);
    for (const extension of extensions) candidates.push(`${parent}${leaf}/index${extension}`);
    candidates.push(`${parent}_${leaf}`);
    for (const extension of extensions) candidates.push(`${parent}_${leaf}${extension}`);
  }

  return candidates.map((candidate) => `./${candidate}`);
}

function packageRootFrom(baseDirectory, packageName) {
  let directory = resolve(baseDirectory);
  while (true) {
    const candidate = resolve(directory, "node_modules", packageName);
    try {
      if (statSync(candidate).isDirectory()) return candidate;
    } catch {}

    const parent = dirname(directory);
    if (parent === directory) return null;
    directory = parent;
  }
}

function packageTarget(packageRoot, target, { exportTarget = false, pattern = null, fromImport = false } = {}) {
  if (typeof target !== "string") {
    throw new Error(`Invalid package target in ${packageRoot}/package.json`);
  }

  if (pattern !== null) target = target.replaceAll("*", pattern);
  if (!target.startsWith("./")) {
    throw new Error(`Invalid package target ${JSON.stringify(target)} in ${packageRoot}/package.json`);
  }

  const targetPath = resolve(packageRoot, target);
  const outsidePackage = relative(packageRoot, targetPath).startsWith("..");
  if (outsidePackage) {
    throw new Error(`Invalid package target ${JSON.stringify(target)} in ${packageRoot}/package.json`);
  }
  if (exportTarget && !sassFileExtension.test(targetPath)) {
    throw new Error(
      `The export in ${packageRoot}/package.json resolved to ${JSON.stringify(targetPath)}, which is not a '.scss', '.sass', or '.css' file.`
    );
  }

  let resolvedTarget = targetPath;
  if (fromImport && /\.(?:scss|sass)$/i.test(targetPath)) {
    const importOnlyTarget = targetPath.replace(/\.(scss|sass)$/i, ".import.$1");
    if (existsSync(importOnlyTarget)) resolvedTarget = importOnlyTarget;
  }

  return pathToFileURL(resolvedTarget).href;
}

function resolveConditionalExport(packageRoot, value, pattern = null, fromImport = false) {
  if (typeof value === "string") return packageTarget(packageRoot, value, { exportTarget: true, pattern, fromImport });
  if (Array.isArray(value)) {
    for (const candidate of value) {
      const resolved = resolveConditionalExport(packageRoot, candidate, pattern, fromImport);
      if (resolved !== null) return resolved;
    }
    return null;
  }
  if (value === null) return null;
  if (typeof value !== "object") {
    throw new Error(`Invalid package target in ${packageRoot}/package.json`);
  }

  // Sass deliberately selects the first relevant condition in manifest order.
  for (const [condition, candidate] of Object.entries(value)) {
    if (condition !== "sass" && condition !== "style" && condition !== "default") continue;
    return resolveConditionalExport(packageRoot, candidate, pattern, fromImport);
  }
  return null;
}

function resolvePackageExport(packageRoot, exports, subpath, fromImport) {
  if (subpath === "") {
    if (typeof exports === "string" || Array.isArray(exports)) {
      return resolveConditionalExport(packageRoot, exports, null, fromImport);
    }
    if (exports && typeof exports === "object" && "." in exports) {
      return resolveConditionalExport(packageRoot, exports["."], null, fromImport);
    }
    return resolveConditionalExport(packageRoot, exports, null, fromImport);
  }

  if (!exports || typeof exports !== "object" || Array.isArray(exports)) return null;
  const candidates = packageSubpathCandidates(subpath);

  // Exact keys always take precedence over pattern keys in Node package maps.
  for (const candidate of candidates) {
    if (Object.prototype.hasOwnProperty.call(exports, candidate)) {
      return resolveConditionalExport(packageRoot, exports[candidate], null, fromImport);
    }
  }

  for (const [key, value] of Object.entries(exports)) {
    const star = key.indexOf("*");
    if (star === -1) continue;
    const prefix = key.slice(0, star);
    const suffix = key.slice(star + 1);
    for (const candidate of candidates) {
      if (candidate.startsWith(prefix) && candidate.endsWith(suffix) && candidate.length >= prefix.length + suffix.length) {
        const match = candidate.slice(prefix.length, candidate.length - suffix.length || undefined);
        return resolveConditionalExport(packageRoot, value, match, fromImport);
      }
    }
  }

  return null;
}

function parsePackageUrl(url) {
  if (!url.startsWith("pkg:")) return null;
  const specifier = url.slice(4);
  const parts = specifier.split("/");
  const packageParts = specifier.startsWith("@") ? 2 : 1;
  if (parts.length < packageParts || parts.slice(0, packageParts).some((part) => !part)) return null;

  const packageName = parts.slice(0, packageParts).join("/");
  const subpath = parts.slice(packageParts).join("/");
  if (packageName.includes("\\") || packageName.includes("..")) return null;
  return { packageName, subpath };
}

function containingDirectory(context, fallback) {
  // The native file importer reports disk-backed parents as absolute paths.
  // compileString with a file URL keeps its URL spelling.
  if (context?.containingUrl && isAbsolute(context.containingUrl)) {
    return dirname(context.containingUrl);
  }
  if (context?.containingUrl?.startsWith("file:")) {
    try { return dirname(fileURLToPath(context.containingUrl)); } catch {}
  }
  return fallback;
}

function lowerNodePackageImporters(importers) {
  if (!importers) return importers;
  return importers.map((importer) => {
    if (!(importer instanceof NodePackageImporter)) return importer;
    // Each lowering belongs to one compilation, including concurrent calls
    // sharing an importer. Direct calls and user overrides stay uncached.
    const cache = { roots: new Map(), manifests: new Map() };
    const adapter = {
      findFileUrl(url, context) {
        const find = importer.findFileUrl;
        if (find !== builtinFindFileUrl) return find.call(importer, url, context);
        return resolvePackageUrl(importer.entryPointDirectory, url, context, cache);
      },
    };
    // Don't read a getter or consult a user proxy to decide whether it's
    // safe to skip a call. Both property reads above must be unobservable.
    if (packageInstances.has(importer) &&
        Object.getPrototypeOf(importer) === NodePackageImporter.prototype &&
        !Object.prototype.hasOwnProperty.call(importer, "findFileUrl") &&
        ownValue(NodePackageImporter.prototype, "findFileUrl") === builtinFindFileUrl &&
        typeof ownValue(importer, "entryPointDirectory") === "string") {
      nativeBinding.markPackageImporter(adapter);
    }
    return adapter;
  });
}

function ownValue(object, key) {
  const descriptor = Object.getOwnPropertyDescriptor(object, key);
  return descriptor && Object.prototype.hasOwnProperty.call(descriptor, "value") ? descriptor.value : undefined;
}

// A method can change *during* a compile, even from another importer.
// Observe writes to both the instance and its prototype so active native
// filters can fall back to the dynamic lookup above. Assignment to a data
// property also goes through defineProperty.
const packageInstances = new WeakSet();
const packageMutations = {
  defineProperty(target, key, descriptor) {
    // Initializing or replacing a plain directory value keeps reads inert.
    if (key === "findFileUrl" || (key === "entryPointDirectory" && ("get" in descriptor || "set" in descriptor))) {
      nativeBinding.invalidatePackageImporters();
    }
    return Reflect.defineProperty(target, key, descriptor);
  },
  deleteProperty(target, key) {
    if (key === "findFileUrl" || key === "entryPointDirectory") nativeBinding.invalidatePackageImporters();
    return Reflect.deleteProperty(target, key);
  },
  setPrototypeOf(target, prototype) {
    nativeBinding.invalidatePackageImporters();
    return Reflect.setPrototypeOf(target, prototype);
  },
};

// A function constructor lets us install a proxy as the public prototype.
export function NodePackageImporter(entryPointDirectory) {
  if (!new.target) throw new TypeError("NodePackageImporter requires new");
  if (entryPointDirectory === undefined) {
    if (!process.argv[1]) {
      throw new Error("NodePackageImporter requires a Node.js entrypoint directory");
    }
    entryPointDirectory = dirname(resolve(process.argv[1]));
  } else {
    entryPointDirectory = resolve(entryPointDirectory);
  }
  let instance = this;
  if (new.target === NodePackageImporter && nativeBinding?.markPackageImporter) {
    instance = new Proxy(this, packageMutations);
    packageInstances.add(instance);
  }
  instance.entryPointDirectory = entryPointDirectory;
  return instance;
}

const builtinFindFileUrl = function findFileUrl(url, context) {
  return resolvePackageUrl(this.entryPointDirectory, url, context);
};
Object.defineProperty(NodePackageImporter.prototype, "findFileUrl", {
  value: builtinFindFileUrl, writable: true, configurable: true,
});
Object.defineProperty(NodePackageImporter, "prototype", {
  value: nativeBinding?.markPackageImporter
    ? new Proxy(NodePackageImporter.prototype, packageMutations)
    : NodePackageImporter.prototype,
  writable: false,
});

function resolvePackageUrl(entryPointDirectory, url, context, cache) {
  const parsed = parsePackageUrl(url);
  if (!parsed) return null;

  // A nested node_modules can shadow a package visible to another file.
  const base = containingDirectory(context, entryPointDirectory);
  let roots = cache?.roots.get(base);
  let packageRoot = roots?.get(parsed.packageName);
  if (!packageRoot) {
    packageRoot = packageRootFrom(base, parsed.packageName);
    if (!packageRoot) return null;
    if (cache) {
      if (!roots) {
        roots = new Map();
        cache.roots.set(base, roots);
      }
      roots.set(parsed.packageName, packageRoot);
    }
  }

  let manifest = cache?.manifests.get(packageRoot);
  if (manifest === undefined) {
    const path = resolve(packageRoot, "package.json");
    manifest = existsSync(path) ? JSON.parse(readFileSync(path, "utf8")) : {};
    cache?.manifests.set(packageRoot, manifest);
  }

  // Target selection still depends on the subpath and @import vs @use.
  if (manifest.exports !== undefined) {
    return resolvePackageExport(packageRoot, manifest.exports, parsed.subpath, context?.fromImport === true);
  }

  if (parsed.subpath === "") {
    const entry = manifest.sass || manifest.style;
    if (entry) return packageTarget(packageRoot, entry, { fromImport: context?.fromImport === true });
    return pathToFileURL(resolve(packageRoot, "index")).href;
  }

  const subpath = resolve(packageRoot, parsed.subpath);
  if (relative(packageRoot, subpath).startsWith("..")) return null;
  return pathToFileURL(subpath).href;
}

// --- WASM fallback ---

let wasmBinding = null;

function loadWasm() {
  if (wasmBinding) return wasmBinding;

  const { initSync, compile: wasmCompile, compile_file: wasmCompileFile } =
    require("./grass.js");

  const wasmBytes = readFileSync(resolve(__dirname, "grass_bg.wasm"));
  initSync({ module: wasmBytes });

  wasmBinding = { compile: wasmCompile, compile_file: wasmCompileFile };
  return wasmBinding;
}

// --- Filesystem callbacks for WASM ---

function statCandidate(path) {
  try { return statSync(path, { throwIfNoEntry: false }); } catch { return undefined; }
}

// Node's path operations treat the '?' in extended-length paths as the
// server name. Expose the underlying volume before resolving rooted imports.
function windowsVolumePath(path) {
  return path.replace(/\//g, "\\")
    .replace(/^\\\\\?\\UNC\\/i, "\\\\")
    .replace(/^\\\\\?\\(?=[A-Za-z]:\\)/, "");
}

// Rust's wasm32 Path splits on '/' only. Keep the leading backslashes
// of a UNC root so Path normalization doesn't collapse them to one slash.
function wasmPath(path) {
  if (process.platform !== "win32") return path;
  path = windowsVolumePath(path);
  // A drive-relative load path (S:dir) also needs its drive's cwd.
  const local = parse(path).root ? resolve(path) : normalize(path).replace(/\\$/, "");
  const normalized = local.replace(/^[a-z]:/, (drive) => drive.toUpperCase());
  return normalized.startsWith("\\\\")
    ? "\\\\" + normalized.slice(2).replace(/\\/g, "/")
    : normalized.replace(/\\/g, "/");
}

// Match native Grass's eq_ignore_ascii_case, leaving non-ASCII letters intact.
function asciiLower(name) {
  return name.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
}

function listedName(parent, given) {
  try {
    const entries = readdirSync(parent);
    if (entries.includes(given)) return given;
    const folded = asciiLower(given);
    const matches = entries.filter((entry) => asciiLower(entry) === folded);
    if (matches.length === 1) return matches[0];
  } catch {} // A searchable directory need not be listable.
  return given;
}

// Like native Grass, correct case without substituting a symlink target.
// Only walk ancestors when realpath differs or fails, and share their spelling
// within one compile (e.g. every file under /var on macOS).
function correctPathCase(path, directoryCases) {
  const parent = dirname(path);
  if (parent === path) return path;
  let real;
  try {
    real = realpathSync.native(path);
    if (real === path) return path;
  } catch {} // SMB may allow reads and listings but deny final-path lookup.

  let name;
  try {
    if (lstatSync(path).isSymbolicLink()) {
      // Dart Sass excludes directories when listing possible link names.
      // Preserve directory links even when final-path lookup was denied.
      if (statCandidate(path)?.isDirectory()) name = basename(path);
    } else if (real !== undefined) {
      name = basename(real);
    }
  } catch {} // Try a directory listing when metadata is inaccessible.

  if (!directoryCases.has(parent)) {
    directoryCases.set(parent, correctPathCase(parent, directoryCases));
  }
  return join(directoryCases.get(parent), name ?? listedName(parent, basename(path)));
}

// The wasm32 parent of C:/file is C:, which Node would otherwise
// interpret as the drive's working directory.
function windowsDirectory(dir) {
  return /^[A-Za-z]:$/.test(dir) ? dir + "/" : dir || ".";
}

function resolveWindowsImport(directory, path) {
  path = windowsVolumePath(path);
  // A drive prefix replaces the base even in S:theme, which uses the
  // drive's working directory. A lone slash retains the containing volume.
  if (!/^[A-Za-z]:/.test(path)) {
    const base = windowsDirectory(directory);
    // Keep relative candidates relative in compileString conflict diagnostics.
    path = isAbsolute(path) ? resolve(base, path) : join(base, path);
  }
  const candidate = wasmPath(path);
  // Only the host understands Windows volume roots. Tell WASM directly
  // when to look for an index without probing a nonexistent parent.
  return [candidate, parse(candidate).root === candidate];
}

// Mirror entry_display_path in fs.rs. Preserve leading .. components and
// take the surviving names from disk. Windows path.relative folds case,
// even when two directories differing only in case are distinct.
function entryDisplayPath(path, canonical) {
  // A rooted path without a volume is relative to the current drive.
  // Native Windows Grass retains the original spelling for this case.
  if (process.platform === "win32" && /^[\\/](?![\\/])/.test(path)) return path;
  if (isAbsolute(path)) return normalize(canonical);
  if (parse(path).root) return path; // Drive-relative, e.g. C:entry.scss.
  const parts = normalize(path).split(sep);
  const names = normalize(canonical).split(sep);
  for (let i = parts.length - 1; i >= 0 && parts[i] !== ".."; i--) {
    parts[i] = names.pop();
  }
  return parts.join(sep);
}

function wasmFs(entry) {
  const directoryCases = new Map();
  function canonicalizeFile(path) {
    if (process.platform === "win32") path = windowsVolumePath(path);
    const absolute = resolve(path);
    if (process.platform !== "darwin" && process.platform !== "win32") return absolute;
    return wasmPath(correctPathCase(absolute, directoryCases));
  }
  const canonical = entry === undefined ? undefined : canonicalizeFile(entry);
  const display = entry === undefined ? undefined : entryDisplayPath(entry, canonical);
  return {
    ...fsCallbacks,
    display,
    stringWithoutUrl: entry === undefined,
    resolveWindowsImport: process.platform === "win32" ? resolveWindowsImport : undefined,
    read(path) {
      return readFileSync(resolve(path === display ? entry : path));
    },
    canonicalize(path) {
      if (path === display) return canonical;
      if (entry === undefined && path === "stdin") return path;
      return canonicalizeFile(path);
    },
  };
}

const fsCallbacks = {
  is_file(path) {
    return statCandidate(path)?.isFile() ?? false;
  },
  is_dir(path) {
    return statCandidate(path)?.isDirectory() ?? false;
  },
  resolve_first_existing(candidates) {
    for (const p of candidates) {
      if (statCandidate(p)?.isFile()) return p;
    }
    return null;
  },
  // Batches many per-candidate is_file/is_dir crossings into a single
  // directory read: each entry is a 1-char kind tag ("f"/"d"/other) followed
  // by the entry name.
  readdirSync(dir) {
    if (process.platform === "win32") dir = windowsDirectory(dir);
    let entries;
    try {
      entries = readdirSync(dir || ".", { withFileTypes: true });
    } catch (error) {
      if (error.code === "ENOENT" || error.code === "ENOTDIR") return [];
      // An unreadable directory can still contain readable files. The
      // WASM bridge catches this and falls back to individual stat probes.
      throw error;
    }
    return entries.map((e) => {
      let kind = "o";
      try {
        if (e.isFile()) kind = "f";
        else if (e.isDirectory()) kind = "d";
      } catch {}
      return kind + e.name;
    });
  },
};

// --- Public API ---

function makeResult(css, inputPath, sourceMap) {
  const loadedUrls = [];
  if (inputPath) loadedUrls.push(pathToFileURL(resolve(inputPath)));
  return { css, loadedUrls, sourceMap };
}

function buildOptions(options) {
  return {
    style: options.style || "expanded",
    loadPaths: options.loadPaths || [],
    quiet: options.quietDeps || options.quiet || false,
    charset: options.charset !== undefined ? options.charset : true,
    sourceMap: options.sourceMap || false,
    sourceMapIncludeSources: options.sourceMapIncludeSources || false,
    functions: options.functions,
    importers: options.importers,
  };
}

// options.functions/importers/importer/url require the native binding —
// silently dropping them on the WASM fallback would change compile output
// (a missing custom function/importer is a different Sass program), so we
// reject instead.
function assertWasmSupportsOptions(options) {
  if (options.functions !== undefined || options.importers !== undefined || options.importer !== undefined) {
    throw new Error(
      `options.functions and options.importers require the native binding, which is unavailable (WASM fallback active: ${nativeUnavailableReason})`
    );
  }
  if (options.url !== undefined) {
    throw new Error(
      `options.url requires the native binding, which is unavailable (WASM fallback active: ${nativeUnavailableReason})`
    );
  }
}

export function compile(path, options = {}) {
  const opts = buildOptions(options);

  if (nativeBinding) {
    try {
      const result = nativeBinding.compile(path, {
        style: opts.style,
        loadPaths: opts.loadPaths,
        quiet: opts.quiet,
        charset: opts.charset,
        sourceMap: opts.sourceMap,
        sourceMapIncludeSources: opts.sourceMapIncludeSources,
        functions: opts.functions,
        importers: lowerNodePackageImporters(opts.importers),
      });
      return makeResult(result.css, path, result.sourceMap);
    } catch (e) {
      throw new Error(typeof e === "string" ? e : e.message || String(e));
    }
  }

  assertWasmSupportsOptions(options);
  const wasm = loadWasm();
  try {
    const fs = wasmFs(path);
    const result = wasm.compile_file(
      fs.display,
      opts.loadPaths.map(wasmPath),
      opts.style,
      opts.quiet,
      opts.sourceMap,
      opts.sourceMapIncludeSources,
      fs
    );
    return makeResult(result.css, path, result.sourceMap);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e.message || String(e));
  }
}

export function compileString(source, options = {}) {
  const opts = buildOptions(options);

  if (nativeBinding) {
    try {
      const result = nativeBinding.compileString(source, {
        style: opts.style,
        loadPaths: opts.loadPaths,
        quiet: opts.quiet,
        charset: opts.charset,
        sourceMap: opts.sourceMap,
        sourceMapIncludeSources: opts.sourceMapIncludeSources,
        functions: opts.functions,
        importers: lowerNodePackageImporters(opts.importers),
        url: options.url,
        importer: options.importer,
      });
      return makeResult(result.css, null, result.sourceMap);
    } catch (e) {
      throw new Error(typeof e === "string" ? e : e.message || String(e));
    }
  }

  assertWasmSupportsOptions(options);
  const wasm = loadWasm();
  try {
    const result = wasm.compile(
      source,
      opts.loadPaths.map(wasmPath),
      opts.style,
      opts.quiet,
      opts.sourceMap,
      opts.sourceMapIncludeSources,
      wasmFs()
    );
    return makeResult(result.css, null, result.sourceMap);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e.message || String(e));
  }
}

export function compileAsync(path, options = {}) {
  if (nativeBinding && typeof nativeBinding.compileAsync === "function") {
    const opts = buildOptions(options);
    return nativeBinding
      .compileAsync(path, {
        style: opts.style,
        loadPaths: opts.loadPaths,
        quiet: opts.quiet,
        charset: opts.charset,
        sourceMap: opts.sourceMap,
        sourceMapIncludeSources: opts.sourceMapIncludeSources,
        functions: opts.functions,
        importers: lowerNodePackageImporters(opts.importers),
      })
      .then(
        (result) => makeResult(result.css, path, result.sourceMap),
        (e) => {
          throw new Error(typeof e === "string" ? e : e.message || String(e));
        }
      );
  }
  // WASM (or missing-export) fallback: sync compile off a microtask.
  return Promise.resolve().then(() => compile(path, options));
}

export function compileStringAsync(source, options = {}) {
  if (nativeBinding && typeof nativeBinding.compileStringAsync === "function") {
    const opts = buildOptions(options);
    return nativeBinding
      .compileStringAsync(source, {
        style: opts.style,
        loadPaths: opts.loadPaths,
        quiet: opts.quiet,
        charset: opts.charset,
        sourceMap: opts.sourceMap,
        sourceMapIncludeSources: opts.sourceMapIncludeSources,
        functions: opts.functions,
        importers: lowerNodePackageImporters(opts.importers),
        url: options.url,
        importer: options.importer,
      })
      .then(
        (result) => makeResult(result.css, null, result.sourceMap),
        (e) => {
          throw new Error(typeof e === "string" ? e : e.message || String(e));
        }
      );
  }
  return Promise.resolve().then(() => compileString(source, options));
}

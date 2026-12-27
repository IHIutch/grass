// Finds the files that `pkg:` URLs stand for, in the same steps as Dart Sass.
const fs = require('node:fs');
const {createRequire} = require('node:module');
const path = require('node:path');
const {fileURLToPath, pathToFileURL} = require('node:url');

const directories = new WeakMap();

/** The file that Node.js was started with. */
function entryFile() {
  const file = process.argv[1];
  return require.main?.filename ?? (typeof file === 'string' ? createRequire(file).resolve(file) : undefined);
}

class NodePackageImporter {
  constructor(entryPointDirectory) {
    const entry = entryFile();
    const directory = entryPointDirectory ?? (entry && path.dirname(entry));
    if (directory === undefined) {
      const why = 'because `require.main.filename` is not defined';
      const help = 'Please provide an `entryPointDirectory` to the `NodePackageImporter`.';
      throw new Error(`The Node package importer cannot determine an entry point ${why}. ${help}`);
    }
    directories.set(this, path.resolve(directory));
  }
}

const isFile = file => fs.statSync(file, {throwIfNoEntry: false})?.isFile() ?? false;
const isDirectory = file => fs.statSync(file, {throwIfNoEntry: false})?.isDirectory() ?? false;
const isStylesheet = file => ['.scss', '.sass', '.css'].includes(path.extname(file));
const isObject = value => value !== null && typeof value === 'object' && !Array.isArray(value);

/** The directory of a package, seen from another one. */
function rootOf(name, from) {
  for (;;) {
    const root = path.join(from, 'node_modules', name);
    if (isDirectory(root)) return root;
    if (from === path.dirname(from)) return undefined;
    from = path.dirname(from);
  }
}

/** The names that `exports` can have for what a stylesheet asks for. */
function variantsOf(subpath, isIndex) {
  if (isIndex) subpath = path.join(subpath ?? '', 'index');
  if (subpath === undefined) return [undefined];
  const names = isStylesheet(subpath) ? [subpath] : ['', '.scss', '.sass', '.css'].map(end => subpath + end);
  if (path.basename(subpath).startsWith('_')) return names;
  return [...names, ...names.map(name => path.join(path.dirname(name), `_${path.basename(name)}`))];
}

/** The file for a value in `exports`. `match` is what the `*` of a pattern stands for. */
function targetOf(value, root, match) {
  if (typeof value === 'string') {
    if (!value.startsWith('./')) {
      throw `Export '${value}' must be a path relative to the package root at '${root}'.`;
    }
    if (match === undefined) return path.join(root, decodeURIComponent(value));
    const file = path.join(root, decodeURIComponent(value.replace('*', () => match)));
    return isFile(file) ? file : undefined;
  }
  let choices = value;
  if (isObject(value)) {
    const conditions = Object.keys(value).filter(key => ['sass', 'style', 'default'].includes(key));
    choices = conditions.map(key => value[key]);
  } else if (!Array.isArray(value)) {
    throw `Invalid 'exports' value ${value} in ${path.join(root, 'package.json')}.`;
  }
  for (const choice of choices) {
    const target = choice === null ? undefined : targetOf(choice, root, match);
    if (target !== undefined) return target;
  }
  return undefined;
}

/** Sorts the most specific pattern first. */
const byLength = (a, b) => b.indexOf('*') - a.indexOf('*') || b.length - a.length;

function exportOf(variant, exports, root) {
  const hasPaths = isObject(exports) && Object.keys(exports).some(key => key.startsWith('.'));
  if (variant === undefined) {
    const main = hasPaths ? exports['.'] : exports;
    const isValid = typeof exports === 'string' || isObject(exports);
    return main == null || !isValid ? undefined : targetOf(main, root);
  }
  if (!hasPaths) return undefined;
  const wanted = `./${encodeURI(variant.replaceAll(path.sep, '/')).replaceAll('?', '%3F').replaceAll('#', '%23')}`;
  if (exports[wanted] != null && !wanted.includes('*')) return targetOf(exports[wanted], root);
  const patterns = Object.keys(exports).filter(key => key.split('*').length === 2);
  for (const pattern of patterns.sort(byLength)) {
    const [start, end] = pattern.split('*');
    if (!wanted.startsWith(start) || wanted === start || exports[pattern] === null) continue;
    if (end !== '' && !(wanted.endsWith(end) && wanted.length >= pattern.length)) continue;
    return targetOf(exports[pattern], root, wanted.slice(start.length, wanted.length - end.length));
  }
  return undefined;
}

function inExports(exports, subpath, root, name) {
  if (exports == null) return undefined;
  const keys = isObject(exports) ? Object.keys(exports) : [];
  if (keys.some(key => key.startsWith('.')) && keys.some(key => !key.startsWith('.'))) {
    const found = keys.map(key => `"${key}"`).join(',');
    const what = 'can not have both conditions and paths at the same level';
    throw `\`exports\` in ${name} ${what}.\nFound ${found} in ${path.join(root, 'package.json')}.`;
  }
  for (const isIndex of [false, true]) {
    if (isIndex && subpath !== undefined && path.extname(subpath) !== '') break;
    const all = variantsOf(subpath, isIndex).map(variant => exportOf(variant, exports, root));
    const files = [...new Set(all.filter(file => file !== undefined))];
    if (files.length === 1) return files[0];
    if (files.length === 0) continue;
    const what = `Unable to determine which of multiple potential resolutions found for ${subpath ?? 'root'} in ${name}`;
    throw `${what} should be used. \n\nFound:\n${files.join('\n')}`;
  }
  return undefined;
}

function manifestOf(root, name) {
  const file = path.join(root, 'package.json');
  let text;
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch (error) {
    // As Dart Sass has it: the text between the code and the path.
    throw error.message.replace(/^\w+: |, \w+( '.*')?$/gs, '');
  }
  let manifest;
  try {
    manifest = JSON.parse(text);
  } catch (error) {
    throw `Failed to parse ${file} for "pkg:${name}": FormatException: ${error}`;
  }
  if (isObject(manifest)) return manifest;
  throw `Failed to parse ${file} for "pkg:${name}": it is not an object.`;
}

/** A file that a package names, or its version for `@import`. Dart Sass changes it to lower case on Windows. */
function exact(file, fromImport) {
  const end = path.extname(file);
  const special = `${file.slice(0, -end.length)}.import${end}`;
  const found = fromImport && isFile(special) ? special : file;
  return {url: pathToFileURL(process.platform === 'win32' ? found.toLowerCase() : found).href, isExact: true};
}

/**
 * The URL of the file that a `pkg:` URL stands for. If it isn't exact, it can lack
 * an extension like a path in `@use`, and with `false` it gets lower case on Windows
 * too. `from` gives the URL of the stylesheet.
 */
function findInPackages(importer, {url, fromImport}, from) {
  if (!url.startsWith('pkg:')) return {};
  const [, whole, more] = /^pkg:([^?#]*)(.*)$/s.exec(url);
  if (whole.startsWith('//')) throw 'A pkg: URL must not have a host, port, username or password.';
  if (whole.startsWith('/')) throw "A pkg: URL's path must not begin with /.";
  if (whole === '') throw 'A pkg: URL must not have an empty path.';
  if (more !== '') throw 'A pkg: URL must not have a query or fragment.';
  const containing = from();
  const isOnDisk = containing?.startsWith('file:');
  const directory = isOnDisk ? path.dirname(fileURLToPath(containing)) : directories.get(importer);

  const parts = whole.split('/').filter(part => part !== '');
  let name = decodeURIComponent(parts.shift());
  if (name.startsWith('@') && parts.length > 0) name += `/${parts.shift()}`;
  const subpath = parts.length > 0 ? decodeURIComponent(parts.join('/')).replaceAll('/', path.sep) : undefined;
  if (/^\.|[\\%]|^@[^/]*$/.test(name)) return {};
  const root = rootOf(name, directory);
  if (root === undefined) return {};

  const manifest = manifestOf(root, name);
  const file = inExports(manifest.exports, subpath, root, name);
  if (file !== undefined) {
    if (isStylesheet(file)) return exact(file, fromImport);
    const what = `The export for '${subpath ?? 'root'}' in '${name}' resolved to '${file}'`;
    throw `${what}, which is not a '.scss', '.sass', or '.css' file.`;
  }
  if (subpath !== undefined) return {url: pathToFileURL(path.join(root, subpath)).href};
  const field = [manifest.sass, manifest.style].find(value => typeof value === 'string' && isStylesheet(value));
  if (field !== undefined) return exact(path.join(root, field), fromImport);
  return {url: pathToFileURL(path.join(root, 'index')).href, isExact: false};
}

module.exports = {NodePackageImporter, findInPackages};

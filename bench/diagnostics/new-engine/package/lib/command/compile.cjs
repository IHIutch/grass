// Compiles files and writes what comes out of it.
const fs = require('node:fs');
const path = require('node:path');
const {fileURLToPath} = require('node:url');
require('../node.cjs');
const {readOptions} = require('../options.cjs');
const {Logger} = require('../messages.cjs');
const platform = require('../platform.cjs');

/** A path as messages show it: from the working directory, unless that is longer. */
function shown(file) {
  const [normal, way] = [path.normalize(file), path.relative('', file) || '.'];
  const length = name => name.split(path.sep).filter(Boolean).length + path.isAbsolute(name);
  return length(way) > length(normal) ? normal : way;
}

/** The URL of a relative or an absolute path. A colon in the first part would end a scheme. */
function urlOf(file) {
  const url = encodeURI(file.replaceAll(path.sep, '/')).replace(/[?#]/g, encodeURIComponent);
  // Those of Windows start with `C:/`, or `//` for another computer.
  if (path.isAbsolute(file)) return `file:${url.startsWith('//') ? '' : url.startsWith('/') ? '//' : '///'}${url}`;
  return url.replace(/^[^/]*/, first => first.replaceAll(':', '%3A'));
}

/** The arguments for the engine, and what is wrong with them as text. */
function prepare(options, entry) {
  const said = [];
  platform.print = text => said.push(text);
  const importers = Array.from({length: options.packages}, () => new platform.NodePackageImporter('.'));
  const logger = options.quiet ? Logger.silent : undefined;
  const compile = readOptions(entry, {...options.api, importers, logger}, false);
  if (entry.text !== undefined && !entry.path) {
    // Only this finds files in the working directory, which is deprecated.
    compile.settings.importers.splice(-1, 1, {kind: 'here', schemes: [], directory: platform.absolute('.')});
  }
  return {compile, said};
}

async function readInput() {
  const parts = [];
  for await (const part of process.stdin) parts.push(part);
  return new TextDecoder().decode(Buffer.concat(parts));
}

/** Compiles a file or standard input. */
async function run(options, source, sessions) {
  const started = new Date();
  let entry = {file: source};
  const {api} = options;
  if (source === undefined) {
    entry = {text: await readInput()};
    options = {...options, api: {...api, syntax: options.indented ? 'indented' : 'scss'}};
  } else if (options.indented && path.extname(source) !== '.sass' && fs.existsSync(source)) {
    entry = {text: fs.readFileSync(source, 'utf8'), path: source};
    options = {...options, api: {...api, syntax: 'indented', url: urlOf(path.resolve(source))}};
  }
  const {compile, said} = prepare(options, entry);
  const done = await platform.runAsync(compile, sessions);
  if (done.failed != null) {
    const text = `Error: ${done.failed}`;
    Object.assign(done, {error: {message: done.failed, text}, plain: [text, text]});
  }
  return {started, done, said: [...said, ...done.said.map(({text}) => text)]};
}

const timeOf = file => fs.statSync(file).mtime.getTime();

/** Whether a file that a compile used is newer than the CSS, or one is missing. */
function isOutdated({error, unread, loaded}, destination) {
  try {
    const time = timeOf(destination);
    const isMissing = /^(Can't find stylesheet|It's not clear which file)|already being loaded/;
    if (unread || isMissing.test(error?.message)) return true;
    return loaded.some(url => url.startsWith('file:') && timeOf(fileURLToPath(url)) > time);
  } catch {
    return true;
  }
}

/** A CSS file gets the time when its compile started, so that a later edit is newer. */
function write(file, text, started) {
  try {
    fs.mkdirSync(path.dirname(file), {recursive: true});
  } catch (error) {
    // On a drive that doesn't exist, the file is what the error should be about.
    if (error.code !== 'ENOENT') throw error;
  }
  fs.writeFileSync(file, text);
  try {
    fs.utimesSync(file, started, started);
  } catch {
    // It is as good with another time.
  }
}

/** Writes the source map, and returns the comment that leads to it. */
function writeMap(options, {mappings, sources, contents}, destination, started) {
  const from = url => {
    if (!url.startsWith('file:')) return url;
    const file = fileURLToPath(url);
    if (options.absoluteUrls || options.isPrinted) return urlOf(file);
    return urlOf(path.relative(path.dirname(destination), file));
  };
  const map = {version: 3, sourceRoot: '', sources: sources.map(from), names: [], mappings};
  if (destination !== undefined) map.file = urlOf(path.basename(destination));
  if (contents) map.sourcesContent = contents;
  let url = `data:application/json;charset=utf-8,${encodeURI(JSON.stringify(map)).replaceAll('#', '%23')}`;
  if (!options.embedSourceMap) {
    write(`${destination}.map`, JSON.stringify(map), started);
    url = urlOf(`${path.basename(destination)}.map`);
  }
  const space = options.api.style === 'compressed' ? '' : '\n\n';
  return `${space}/*# sourceMappingURL=${url.replaceAll('*/', '%2A/')} */`;
}

/** A text as Sass writes a string, in ASCII. */
function quoted(text) {
  const quote = text.includes('"') && !text.includes("'") ? "'" : '"';
  const inside = text.replace(/[\0-\x08\n-\x1f\x7f"\\]|[^\0-\x7f]/gu, (char, at) => {
    if (char === '"') return quote === '"' ? '\\"' : char;
    if (char === '\\') return '\\\\';
    const isLetter = char > '\x7f' && !/\p{Co}/u.test(char);
    const next = text[at + char.length] ?? '';
    return `\\${char.codePointAt(0).toString(16)}${isLetter || /[\da-f \t]/i.test(next) ? ' ' : ''}`;
  });
  return quote + inside + quote;
}

/** A stylesheet that shows an error in the browser. */
const inComment = text => text.replaceAll('*/', '*∕').replaceAll('\r\n', '\n').replaceAll('\n', '\n * ');
const errorCss = ([text, ascii]) => `/* ${inComment(ascii)} */

body::before {
  font-family: "Source Code Pro", "SF Mono", Monaco, Inconsolata, "Fira Mono",
      "Droid Sans Mono", monospace, monospace;
  white-space: pre;
  display: block;
  padding: 1em;
  margin-bottom: 1em;
  border-bottom: 2px solid black;
  content: ${quoted(text)};
}`;

function put(text, destination, started) {
  if (destination !== undefined) return write(destination, `${text}\n`, started);
  if (text === '') return;
  // Whoever reads this may stop early, like `head`. Other messages fail then, as in `sass`.
  process.stdout.once('error', error => {
    if (error.code !== 'EPIPE') throw error;
  });
  process.stdout.write(`${text}\n`);
}

const paint = (options, code, text) => (options.color ? `\x1b[${code}m${text}\x1b[0m` : text);

/** A path from the current directory, unless the file is on another drive. */
function near(file) {
  const way = path.relative('', file);
  return path.isAbsolute(way) ? file : way;
}

/** Writes the result of a compile. Returns the text of an error and its exit code. */
function finish(options, {source, destination}, {started, done, said}) {
  said.forEach(text => process.stderr.write(`${text}\n`));
  if (done.unread) return [66, `Error reading ${near(source)}: ${done.unread.at(-1)}.`];
  try {
    if (done.error) {
      if (options.errorCss) put(errorCss(done.plain), destination, started);
      else if (destination !== undefined) fs.rmSync(destination, {force: true});
      return [65, done.error.text];
    }
    put(done.css + (options.api.sourceMap ? writeMap(options, done, destination, started) : ''), destination, started);
  } catch (error) {
    if (!error.syscall) throw error;
    const what = error.message.replace(/^\w+: /, '').replace(/, \w+( '.*')?$/s, '');
    return [66, `Error reading ${near(error.path ?? destination)}: ${what}.`];
  }
  if (!options.quiet && (options.update || options.watch)) {
    const now = new Date();
    const time = new Date(now - now.getTimezoneOffset() * 60_000).toISOString().slice(0, 16).replace('T', ' ');
    const names = `${source === undefined ? 'stdin' : shown(source)} to ${shown(destination)}`;
    const start = options.color ? '\x1b[90m' : '';
    process.stdout.write(`${start}[${time}] ${paint(options, 32, `Compiled ${names}.`)}\n`);
  }
  return undefined;
}

/**
 * Compiles all entries at once, and prints what they say one after the other.
 * With `isLazy` only what is older than its files counts. `tell` gets each
 * result. Returns whether there was no error.
 */
async function compileAll(options, entries, isLazy, sessions, tell = () => {}) {
  const results = await Promise.all(entries.map(({source}) => run(options, source, sessions)));
  const errors = [];
  for (const [at, result] of results.entries()) {
    const entry = entries[at];
    tell(entry, result.done);
    const isPair = entry.source !== undefined && entry.destination !== undefined;
    if (isLazy && isPair && !isOutdated(result.done, entry.destination)) continue;
    const failed = finish(options, entry, result);
    if (failed) errors.push(failed);
  }
  if (errors.length === 0) return true;
  process.stderr.write(`${errors.map(([, text]) => text).join('\n\n')}\n`);
  process.exitCode = Math.max(process.exitCode ?? 0, ...errors.map(([code]) => code));
  return false;
}

module.exports = {compileAll, paint, prepare};

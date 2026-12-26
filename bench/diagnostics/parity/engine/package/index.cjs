// A stand-in for the npm package `sass` that compiles with the engine. It has
// what the build tools call, to find out what a package has to do itself and
// what only the engine can. A scratch package: no values, no custom functions,
// no `pkg:`, no old API.
//
// PARITY_KEEP is the number of sessions to keep, 32 without it.
const fs = require('node:fs');
const path = require('node:path');
const {fileURLToPath, pathToFileURL} = require('node:url');
const {Session} = require('./engine.node');

const most = Number(process.env.PARITY_KEEP ?? 32);
const then = (value, next) => (typeof value?.then === 'function' ? value.then(next) : next(value));

// ---- files on disk ----------------------------------------------------------

const syntaxes = {'.sass': 'indented', '.css': 'css'};
const isFile = file => fs.statSync(file, {throwIfNoEntry: false})?.isFile() ?? false;

function oneOf(files) {
  const found = files.filter(isFile);
  if (found.length < 2) return found[0];
  const shown = found.map(file => `  ${path.relative(process.cwd(), file)}`).join('\n');
  throw new Error(`It's not clear which file to import. Found:\n${shown}`);
}
const partial = file => [path.join(path.dirname(file), `_${path.basename(file)}`), file];
const withEnding = file =>
  oneOf(['.sass', '.scss'].flatMap(end => partial(file + end))) ?? oneOf(partial(`${file}.css`));

/** The file that a path without an ending means. */
function find(file, fromImport) {
  const end = path.extname(file);
  if (['.scss', '.sass', '.css'].includes(end)) {
    return (fromImport && oneOf(partial(`${file.slice(0, -end.length)}.import${end}`))) || oneOf(partial(file));
  }
  const name = file => (fromImport && withEnding(`${file}.import`)) || withEnding(file);
  return name(file) ?? name(path.join(file, 'index'));
}

/** Finds files, relative to a directory if there is one. */
const disk = directory => ({
  canonicalize(url, {fromImport}) {
    const scheme = /^[a-z][a-z0-9+.-]*:/i.exec(url)?.[0];
    if (scheme ? scheme !== 'file:' : directory === undefined) return null;
    const found = find(scheme ? fileURLToPath(url) : path.resolve(directory, decodeURI(url)), fromImport);
    return found ? pathToFileURL(found) : null;
  },
  load(url) {
    const file = fileURLToPath(url);
    const syntax = syntaxes[path.extname(file)] ?? 'scss';
    return {contents: fs.readFileSync(file, 'utf8'), syntax, sourceMapUrl: url};
  },
});
const anywhere = disk();

/** An importer that only says where a file is. */
const finder = of => ({
  canonicalize(url, context) {
    if (url.startsWith('file:')) return anywhere.canonicalize(url, context);
    return then(of.findFileUrl(url, context), found => found && anywhere.canonicalize(String(found), context));
  },
  load: anywhere.load,
});
const importer = of => (of.findFileUrl ? finder(of) : of);
const nowhere = {canonicalize: () => null};

// ---- sessions ---------------------------------------------------------------

/** What the thread of a session may ask while it compiles. */
function reply(compile, event) {
  const at = event.importer;
  const of = at === compile.importers.length ? compile.own : compile.importers[at];
  if (event.kind === 'canonicalize') {
    let looked = false;
    const context = {
      fromImport: event.fromImport,
      get containingUrl() {
        looked = true;
        return event.containing ? new URL(event.containing) : null;
      },
    };
    const answer = found => ({found: found == null ? undefined : String(found), looked});
    return then(of.canonicalize(event.url, context), answer);
  }
  if (event.url === compile.url) {
    return {found: compile.source, syntax: compile.syntax, sourceMapUrl: compile.url || undefined};
  }
  return then(of.load(new URL(event.url)), loaded => {
    if (loaded == null) return {};
    compile.texts.set(String(loaded.sourceMapUrl ?? event.url), loaded.contents);
    return {found: loaded.contents, syntax: loaded.syntax, sourceMapUrl: loaded.sourceMapUrl?.toString()};
  });
}

const failed = error => ({error: error?.message ?? String(error)});

class Kept {
  constructor(settings, sync) {
    this.sync = sync;
    this.queue = Promise.resolve();
    this.waiting = 0;
    this.used = 0;
    this.source = '';
    this.session = new Session(settings, sync ? undefined : event => this.on(event));
  }

  on(event) {
    if (event.kind === 'css' || event.kind === 'error') return this.done(event);
    const answer = value => this.session.answer(value);
    try {
      const value = reply(this.compile, event);
      if (typeof value.then === 'function') value.then(answer, error => answer(failed(error)));
      else answer(value);
    } catch (error) {
      answer(failed(error));
    }
  }

  runSync(compile) {
    this.source = compile.source;
    this.session.answer({});
    for (;;) {
      const event = this.session.wait();
      if (event.kind === 'css' || event.kind === 'error') return event;
      let value;
      try {
        value = reply(compile, event);
        if (typeof value.then === 'function') throw new Error('A promise needs a function whose name ends in Async.');
      } catch (error) {
        value = failed(error);
      }
      this.session.answer(value);
    }
  }

  /** Compiles once all others that wait for this session are done. */
  run(compile) {
    this.source = compile.source;
    this.waiting++;
    const mine = this.queue.then(
      () =>
        new Promise(resolve => {
          // The thread alone doesn't keep the program alive.
          const alive = setInterval(() => {}, 1 << 30);
          this.compile = compile;
          this.done = event => (clearInterval(alive), this.waiting--, resolve(event));
          this.session.answer({});
        }),
    );
    this.queue = mine;
    return mine;
  }
}

/** Which part of the lines of two texts is in both. */
function alike(a, b) {
  const [ours, theirs] = [a.split('\n'), b.split('\n')];
  const left = new Map();
  for (const line of ours) left.set(line, (left.get(line) ?? 0) + 1);
  const shared = theirs.filter(line => left.get(line) > 0 && left.set(line, left.get(line) - 1));
  return shared.length / Math.max(ours.length, theirs.length);
}

class Sessions {
  all = new Map();
  clock = 0;

  /**
   * The session for a compile. Nothing says that one follows another one, so
   * that is a guess: the URL and all settings are the same, and of the sessions
   * with these the one whose last source was most like this one. The same source
   * waits for a busy session, since then nothing is left to do.
   */
  take(settings, source, sync) {
    const key = JSON.stringify([settings, sync]);
    const same = this.all.get(key) ?? [];
    this.all.set(key, same);
    let found = same.find(kept => kept.source === source);
    if (!found) {
      const idle = same.filter(kept => kept.waiting === 0);
      const [best] = idle.map(kept => [alike(kept.source, source), kept]).sort((a, b) => b[0] - a[0]);
      if (best?.[0] > 0.5) found = best[1];
    }
    if (!found) same.push((found = new Kept(settings, sync)));
    found.used = ++this.clock;
    return found;
  }

  /** Ends those that were used least recently. */
  trim(keep = most) {
    const all = [...this.all].flatMap(([key, same]) => same.map(kept => ({key, kept})));
    const idle = all.filter(({kept}) => kept.waiting === 0).sort((a, b) => a.kept.used - b.kept.used);
    for (const {key, kept} of idle.slice(0, Math.max(0, all.length - keep))) {
      kept.session.close();
      const same = this.all.get(key);
      same.splice(same.indexOf(kept), 1);
      if (same.length === 0) this.all.delete(key);
    }
  }
}

// ---- compiling --------------------------------------------------------------

const place = ([offset, line, column]) => ({offset, line, column});
const spanOf = span =>
  span && {
    url: span.url ? new URL(span.url) : null,
    start: place(span.start),
    end: place(span.end),
    text: span.text,
    context: span.context,
  };

class Exception extends Error {
  constructor(event) {
    super(event.text.replace(/^Error: /, ''));
    this.sassMessage = event.message;
    this.sassStack = event.stack;
    this.span = spanOf(event.span);
    delete this.stack;
    Error.captureStackTrace?.(this, Exception);
  }
  get name() {
    return 'Error';
  }
  toString() {
    return `Error: ${this.message}`;
  }
}

function say(said, logger) {
  for (const one of said) {
    const own = one.debug ? logger?.debug : logger?.warn;
    if (!own) {
      console.error(one.text);
    } else if (one.debug) {
      own.call(logger, one.message, {span: spanOf(one.span)});
    } else {
      const deprecation = one.deprecation
        ? {deprecation: true, deprecationType: {id: one.deprecation, status: 'active'}}
        : {deprecation: false};
      own.call(logger, one.message, {...deprecation, span: spanOf(one.span), stack: one.stack ?? 'null'});
    }
  }
}

const id = deprecation => (typeof deprecation === 'string' ? deprecation : deprecation.id);

function prepare(source, options = {}) {
  const url = options.url ? String(options.url) : '';
  const own = options.importer ? importer(options.importer) : url.startsWith('file:') ? anywhere : nowhere;
  const importers = [...(options.importers ?? []).map(importer), ...(options.loadPaths ?? []).map(at => disk(at))];
  const settings = {
    url,
    compressed: options.style === 'compressed',
    sourceMap: Boolean(options.sourceMap),
    ascii: options.alertAscii ?? false,
    color: options.alertColor ?? false,
    directory: process.cwd(),
    quietDeps: options.quietDeps ?? false,
    verbose: options.verbose ?? false,
    quiet: false,
    silence: (options.silenceDeprecations ?? []).map(id),
    // Not those of a version.
    fatal: (options.fatalDeprecations ?? []).map(id).filter(id => typeof id === 'string'),
    importers: importers.map(of => [of.nonCanonicalScheme ?? []].flat()),
  };
  const syntax = options.syntax ?? 'scss';
  return {settings, compile: {source, syntax, url, own, importers, texts: new Map([[url, source]])}};
}

function finish(event, compile, options) {
  say(event.said, options?.logger);
  module.exports.parity.last = event;
  if (event.kind === 'error') {
    if (event.unsupported) throw new Error(`The engine does not support this: ${event.text}`);
    throw new Exception(event);
  }
  let {css, mappings} = event;
  if (options?.charset === false) {
    // The map counts that line.
    if (css.startsWith('@charset "UTF-8";\n')) mappings = mappings?.slice(1);
    css = css.replace(/^(@charset "UTF-8";\n|\uFEFF)/, '');
  }
  const result = {css: css.replace(/\n$/, ''), loadedUrls: event.loaded.map(url => new URL(url))};
  if (options?.sourceMap) {
    // The engine names a file by its path.
    const sources = event.sources.map(name => (name.startsWith('/') ? String(pathToFileURL(name)) : name));
    result.sourceMap = {version: 3, sourceRoot: '', sources, names: [], mappings};
    if (options.sourceMapIncludeSources) {
      const text = name => compile.texts.get(name) ?? decodeURIComponent(name.slice(name.indexOf(',') + 1));
      result.sourceMap.sourcesContent = sources.map(text);
    }
  }
  return result;
}

const calls = sessions => ({
  compileString(source, options) {
    const {settings, compile} = prepare(source, options);
    const event = sessions.take(settings, source, true).runSync(compile);
    sessions.trim();
    return finish(event, compile, options);
  },
  async compileStringAsync(source, options) {
    const {settings, compile} = prepare(source, options);
    const event = await sessions.take(settings, source, false).run(compile);
    sessions.trim();
    return finish(event, compile, options);
  },
});
const read = (file, options) => [
  fs.readFileSync(file, 'utf8'),
  {...options, url: pathToFileURL(file), syntax: syntaxes[path.extname(file)] ?? 'scss'},
];
const withFiles = of => ({
  ...of,
  compile: (file, options) => of.compileString(...read(file, options)),
  compileAsync: async (file, options) => of.compileStringAsync(...read(file, options)),
});

const own = new Sessions();
const compiler = () => {
  const sessions = new Sessions();
  // Compiles that still run end by themselves.
  return Object.assign(withFiles(calls(sessions)), {sessions, dispose: async () => sessions.trim(0)});
};

module.exports = {
  ...withFiles(calls(own)),
  initCompiler: compiler,
  initAsyncCompiler: async () => compiler(),
  Exception,
  Logger: {silent: {warn() {}, debug() {}}},
  info: 'dart-sass\t1.109.0\t(Sass Compiler)\t[Scratch]',
  parity: {own, last: undefined},
};

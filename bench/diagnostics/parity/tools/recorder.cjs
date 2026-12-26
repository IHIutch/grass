// Stands in for the npm package `sass` in a project, hands everything on to the
// real one, and writes down what a tool calls: exports, options, questions to
// importers, messages, results and which of their fields it reads.
//
// PARITY_SASS is the real package, PARITY_RECORD the file to append lines of
// JSON to. Texts of files are stored once, under their hash.
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const real = require(process.env.PARITY_SASS);
const started = performance.now();

const texts = new Set();
let [compiles, compilers, running] = [0, 0, 0];
const write = line => fs.appendFileSync(process.env.PARITY_RECORD, JSON.stringify(line) + '\n');
const note = line => write({pid: process.pid, at: Math.round(performance.now() - started), ...line});
const text = contents => {
  if (contents == null) return null;
  const hash = createHash('sha1').update(contents).digest('hex').slice(0, 16);
  if (!texts.has(hash)) {
    texts.add(hash);
    note({event: 'text', hash, contents});
  }
  return hash;
};
const href = url => (url == null ? url : String(url));
const spot = ({offset, line, column}) => ({offset, line, column});
const place = span =>
  span && {
    url: href(span.url),
    start: spot(span.start),
    end: spot(span.end),
    text: span.text,
    context: span.context,
  };
const shown = value =>
  value === undefined
    ? 'undefined'
    : JSON.stringify(value, (key, v) =>
        typeof v === 'function' ? 'function' : v instanceof URL ? `URL ${v.protocol}` : v);

// Notes the fields that the tool reads.
const watched = (target, kind) =>
  new Proxy(target, {
    get(object, key) {
      if (typeof key === 'string') note({event: 'read', kind, key});
      const value = Reflect.get(object, key, object);
      return typeof value === 'function' && key !== 'constructor' ? value.bind(object) : value;
    },
  });

function answer(run, result, then) {
  // Whether a promise comes back decides how the engine has to wait.
  const promise = typeof result?.then === 'function';
  const done = value => (note({event: 'answer', ...run, promise, ...then(value)}), value);
  return promise ? result.then(done) : done(result);
}

function importer(id, at, of) {
  const wrapped = {};
  if (of.nonCanonicalScheme) wrapped.nonCanonicalScheme = of.nonCanonicalScheme;
  for (const kind of ['canonicalize', 'findFileUrl']) {
    if (!of[kind]) continue;
    wrapped[kind] = (url, context) => {
      const run = {id, at, kind, url, fromImport: context.fromImport, containing: href(context.containingUrl)};
      return answer(run, of[kind](url, context), found => ({found: href(found) ?? null}));
    };
  }
  if (of.load) {
    wrapped.load = url =>
      answer({id, at, kind: 'load', url: href(url)}, of.load(url), loaded => ({
        text: text(loaded?.contents),
        syntax: loaded?.syntax,
        sourceMapUrl: href(loaded?.sourceMapUrl),
      }));
  }
  return wrapped;
}

function begin(call, source, options, compiler) {
  const id = ++compiles;
  const seen = {};
  for (const [key, value] of Object.entries(options ?? {})) seen[key] = shown(value);
  note({
    event: 'start',
    id,
    call,
    compiler,
    running: running++,
    source: call.startsWith('compileString') ? text(source) : source,
    url: href(options?.url),
    syntax: options?.syntax,
    options: seen,
  });
  const wrapped = {...options};
  if (options?.importers) {
    wrapped.importers = options.importers.map((of, at) =>
      real.NodePackageImporter && of instanceof real.NodePackageImporter ? of : importer(id, at, of));
  }
  if (options?.importer) wrapped.importer = importer(id, 'own', options.importer);
  const {logger} = options ?? {};
  const said = (kind, own) => (message, context) => {
    note({
      event: 'message',
      id,
      kind,
      message,
      deprecation: context.deprecation && context.deprecationType?.id,
      stack: context.stack,
      span: place(context.span),
    });
    return own?.(message, watched(context, 'logger context'));
  };
  // Without callbacks the package prints. That stays as it is.
  if (logger?.warn || logger?.debug) {
    wrapped.logger = {};
    if (logger.warn) wrapped.logger.warn = said('warn', logger.warn.bind(logger));
    if (logger.debug) wrapped.logger.debug = said('debug', logger.debug.bind(logger));
  }
  const from = performance.now();
  const ended = more => (running--, note({event: 'end', id, ms: performance.now() - from, ...more}));
  return {
    options: wrapped,
    good(result) {
      ended({css: result.css, loadedUrls: result.loadedUrls.map(href), sourceMap: result.sourceMap});
      return watched(result, 'result');
    },
    bad(error) {
      const {message, sassMessage, sassStack} = error;
      ended({error: {name: error.name, message, sassMessage, sassStack, span: place(error.span)}});
      throw error.sassMessage === undefined ? error : watched(error, 'exception');
    },
  };
}

const compiling = (call, run, compiler) =>
  call.endsWith('Async')
    ? async (source, options) => {
        const it = begin(call, source, options, compiler);
        return run(source, it.options).then(it.good, it.bad);
      }
    : (source, options) => {
        const it = begin(call, source, options, compiler);
        let result;
        try {
          result = run(source, it.options);
        } catch (error) {
          it.bad(error);
        }
        return it.good(result);
      };

const calls = ['compile', 'compileString', 'compileAsync', 'compileStringAsync'];
const wrap = compiler => {
  const id = ++compilers;
  note({event: 'compiler', compiler: id});
  const wrapped = {
    dispose() {
      note({event: 'dispose', compiler: id, running});
      return compiler.dispose();
    },
  };
  for (const call of calls) {
    if (compiler[call]) wrapped[call] = compiling(call, compiler[call].bind(compiler), id);
  }
  return wrapped;
};

const mine = {
  ...real,
  // To see whether a tool looks at this.
  info: process.env.PARITY_INFO ?? real.info,
  initCompiler: () => wrap(real.initCompiler()),
  initAsyncCompiler: async () => wrap(await real.initAsyncCompiler()),
};
for (const call of calls) mine[call] = compiling(call, real[call]);
for (const call of ['render', 'renderSync']) {
  mine[call] = (...args) => (note({event: 'start', id: ++compiles, call, options: {}}), real[call](...args));
}
note({event: 'load', package: require('node:path').basename(__dirname)});
module.exports = {};
for (const key of Object.keys(mine)) {
  Object.defineProperty(module.exports, key, {
    enumerable: true,
    get() {
      if (!globalThis.__quiet) note({event: 'read', kind: 'export', key});
      return mine[key];
    },
  });
}

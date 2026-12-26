// The JavaScript API of Dart Sass 1.109.0 on a compiler of its own. See README.md.
const {Version, deprecations} = require('./lib/deprecations.cjs');
const {Exception, Logger, say} = require('./lib/messages.cjs');
const {readOptions, running} = require('./lib/options.cjs');
const {NodePackageImporter} = require('./lib/packages.cjs');
const {runSync, runAsync} = require('./lib/run.cjs');
const {Sessions} = require('./lib/sessions.cjs');

// Tells tests what each compile did. It costs nothing if nobody listens.
const channel = require('node:diagnostics_channel').channel('sass:compile');

/** What the caller gets for the result of a compile. */
function finish(done, compile) {
  channel.publish(done);
  say(done.said, compile.logger);
  if (done.error) throw new Exception(done.error, compile.thrown);
  if (done.failed !== undefined) throw new Error(done.failed);
  const result = {css: done.css, loadedUrls: done.loaded.map(url => new URL(url))};
  if (compile.settings.sourceMap) {
    result.sourceMap = {version: 3, sourceRoot: '', sources: done.sources, names: [], mappings: done.mappings};
    if (done.contents) result.sourceMap.sourcesContent = done.contents;
  }
  return result;
}

function sync(entry, options, sessions) {
  const compile = readOptions(entry, options);
  compile.isSync = true;
  running.add(compile.settings);
  let done;
  try {
    done = runSync(compile, sessions);
  } finally {
    running.delete(compile.settings);
  }
  if (done.unread !== undefined) throw new Error(done.unread.join(': '));
  return finish(done, compile);
}

async function async(entry, options, sessions) {
  const compile = readOptions(entry, options);
  running.add(compile.settings);
  const done = await runAsync(compile, sessions).finally(() => running.delete(compile.settings));
  if (done.unread !== undefined) throw new Error(done.unread.at(-1));
  return finish(done, compile);
}

const isOurs = Symbol();
function check(token, name) {
  if (token === isOurs) return;
  throw new Error(`${name} can not be directly constructed. Please use \`sass.init${name}()\` instead.`);
}

class Compiler {
  #isDisposed = false;
  #sessions = new Sessions();
  constructor(token) {
    check(token, 'Compiler');
  }
  #run(entry, options) {
    if (this.#isDisposed) throw new Error('Compiler has already been disposed.');
    return sync(entry, options, this.#sessions);
  }
  compile(file, options) {
    return this.#run({file: file ?? null}, options);
  }
  compileString(text, options) {
    return this.#run({text}, options);
  }
  dispose() {
    this.#isDisposed = true;
    this.#sessions.close();
  }
}

class AsyncCompiler {
  #isDisposed = false;
  #sessions = new Sessions();
  #running = new Set();
  constructor(token) {
    check(token, 'AsyncCompiler');
  }
  #run(entry, options) {
    if (this.#isDisposed) throw new Error('Compiler has already been disposed.');
    const result = async(entry, options, this.#sessions);
    this.#running.add(result);
    const end = () => this.#running.delete(result);
    result.then(end, end);
    return result;
  }
  compileAsync(file, options) {
    return this.#run({file: file ?? null}, options);
  }
  compileStringAsync(text, options) {
    return this.#run({text}, options);
  }
  async dispose() {
    this.#isDisposed = true;
    await Promise.allSettled(this.#running);
    this.#sessions.close();
  }
}

/** Stands for a part of `sass` that this package lacks, and says so when it is used. */
function missing(name) {
  const fail = () => {
    throw new Error(`sass.${name} is not supported yet by this compiler.`);
  };
  // Nothing is an instance of it, which some programs ask.
  const get = (of, key) => (typeof key === 'symbol' || ['prototype', 'then'].includes(key) ? of[key] : fail());
  return new Proxy(class {}, {get, apply: fail, construct: fail});
}
const lacking = ['render', 'renderSync', 'types', 'NULL', 'TRUE', 'FALSE'];

module.exports = {
  compile: (file, options) => sync({file: file ?? null}, options),
  compileString: (text, options) => sync({text}, options),
  compileAsync: (file, options) => async({file: file ?? null}, options),
  compileStringAsync: (text, options) => async({text}, options),
  initCompiler: () => new Compiler(isOurs),
  initAsyncCompiler: async () => new AsyncCompiler(isOurs),
  Compiler,
  AsyncCompiler,
  Exception,
  Logger,
  NodePackageImporter,
  Version,
  deprecations,
  info: 'dart-sass\t1.109.0\tNAME',
  ...Object.fromEntries(lacking.map(name => [name, missing(name)])),
};

// These take time to load, so whoever needs none doesn't wait for them.
const classes = ['Boolean', 'ArgumentList', 'Calculation', 'Color', 'Function', 'Mixin', 'Module', 'List', 'Map'];
const values = [
  ...['Value', ...classes.map(name => `Sass${name}`), 'SassNumber', 'SassString', 'CalculationOperation'],
  ...['CalculationInterpolation', 'sassNull', 'sassTrue', 'sassFalse'],
];
let loaded;
for (const name of values) {
  const get = () => (loaded ??= require('./lib/values.cjs'))[name];
  Object.defineProperty(module.exports, name, {enumerable: true, get});
}

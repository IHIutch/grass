// The JavaScript API of Dart Sass 1.109.0 on a compiler of its own. See README.md.
const {Version, deprecations} = require('./lib/deprecations.cjs');
const {Exception, Logger, say} = require('./lib/messages.cjs');
const {readOptions} = require('./lib/options.cjs');
const {runSync, runAsync} = require('./lib/run.cjs');

/** What the caller gets for the result of a compile. */
function finish(done, compile) {
  say(done.said, compile.logger);
  if (done.error) throw new Exception(done.error);
  if (done.failed !== undefined) throw new Error(done.failed);
  const result = {css: done.css, loadedUrls: done.loaded.map(url => new URL(url))};
  if (compile.settings.sourceMap) {
    result.sourceMap = {version: 3, sourceRoot: '', sources: done.sources, names: [], mappings: done.mappings};
    if (done.contents) result.sourceMap.sourcesContent = done.contents;
  }
  return result;
}

function sync(entry, options) {
  const compile = readOptions(entry, options);
  compile.isSync = true;
  const done = runSync(compile);
  if (done.unread !== undefined) throw new Error(`${entry.file}: ${done.unread}`);
  return finish(done, compile);
}

async function async(entry, options) {
  const compile = readOptions(entry, options);
  const done = await runAsync(compile);
  if (done.unread !== undefined) throw new Error(done.unread);
  return finish(done, compile);
}

const isOurs = Symbol();
function check(token, name) {
  if (token === isOurs) return;
  throw new Error(`${name} can not be directly constructed. Please use \`sass.init${name}()\` instead.`);
}

class Compiler {
  #isDisposed = false;
  constructor(token) {
    check(token, 'Compiler');
  }
  #run(entry, options) {
    if (this.#isDisposed) throw new Error('Compiler has already been disposed.');
    return sync(entry, options);
  }
  compile(file, options) {
    return this.#run({file: file ?? null}, options);
  }
  compileString(text, options) {
    return this.#run({text}, options);
  }
  dispose() {
    this.#isDisposed = true;
  }
}

class AsyncCompiler {
  #isDisposed = false;
  #running = new Set();
  constructor(token) {
    check(token, 'AsyncCompiler');
  }
  #run(entry, options) {
    if (this.#isDisposed) throw new Error('Compiler has already been disposed.');
    const result = async(entry, options);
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
  }
}

/** Stands for a part of `sass` that this package lacks, and says so when it is used. */
function missing(name) {
  const fail = () => {
    throw new Error(`sass.${name} is not supported yet by this compiler.`);
  };
  const get = (_, key) => (typeof key === 'symbol' || key === 'then' ? undefined : fail());
  return new Proxy(class {}, {get, apply: fail, construct: fail});
}
const values = ['Boolean', 'ArgumentList', 'Calculation', 'Color', 'Function', 'Mixin', 'Module', 'List', 'Map', 'Number'];
const lacking = [
  ...['Value', ...values.map(name => `Sass${name}`), 'SassString', 'CalculationOperation'],
  ...['CalculationInterpolation', 'sassNull', 'sassTrue', 'sassFalse', 'NodePackageImporter'],
  ...['render', 'renderSync', 'types', 'NULL', 'TRUE', 'FALSE'],
];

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
  Version,
  deprecations,
  info: 'dart-sass\t1.109.0\tNAME',
  ...Object.fromEntries(lacking.map(name => [name, missing(name)])),
};

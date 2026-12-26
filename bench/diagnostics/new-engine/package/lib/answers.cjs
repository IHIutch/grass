// What importers and functions answer to the questions of a compile.
const {syntaxOf} = require('./options.cjs');
const {NodePackageImporter, findInPackages} = require('./packages.cjs');

// Only a function needs the classes of values, which take time to load.
let loaded;
const values = () => (loaded ??= require('./values.cjs'));

/** What an error of an importer or a function says. Dart Sass tells apart one that was thrown and a rejected promise. */
function describe(error, isRejected) {
  if (error == null) return isRejected ? 'null' : `Throw of null ('${error}' from JavaScript)`;
  if (Array.isArray(error)) return `[${error.join(', ')}]`;
  if (!isRejected && error instanceof TypeError) return `Error: ${error.message}`;
  if (!isRejected && error instanceof RangeError) return `Invalid argument(s): ${error.message}`;
  try {
    return String(error.message ?? error);
  } catch {
    return 'an error without a text';
  }
}

/** The same, and keeps the stack of what was thrown for the error of the compile. */
function noted(compile, error, isRejected) {
  const message = describe(error, isRejected);
  if (!isRejected && typeof error?.stack === 'string') compile.thrown = {message, stack: error.stack};
  return message;
}

function kindOf(value) {
  if (value == null) return `${typeof value}: null`;
  if (typeof value === 'number' || typeof value === 'boolean') return `${typeof value}: ${value}`;
  const name = typeof value === 'object' ? (value.constructor?.name ?? 'Object') : typeof value;
  return `${name}: Instance of '${name}'`;
}

function checkUrl(url, name) {
  if (url == null || url instanceof URL) return url?.href;
  throw `The ${name}() method must return a URL.`;
}

function checkFile(url, question) {
  const href = checkUrl(url, 'findFileUrl');
  if (href === undefined || href.startsWith('file:')) return href;
  throw `The findFileUrl() must return a URL with scheme file://, was "${question.url}".`;
}

function checkLoaded(result) {
  if (result == null) return [];
  const {contents, syntax, sourceMapUrl} = result;
  if (typeof result === 'object' && typeof contents !== 'string') {
    throw `Invalid argument (contents): must be a string but was: ${kindOf(contents)}`;
  }
  if (syntax == null) throw 'The load() function must return an object with contents and syntax fields.';
  syntaxOf(syntax);
  if (sourceMapUrl == null) return [contents, syntax];
  if (!URL.canParse(sourceMapUrl)) throw 'Invalid argument (sourceMapUrl): must be absolute';
  return [contents, syntax, new URL(sourceMapUrl).href.replaceAll(' ', '%20')];
}

/** What is wrong with the result of a function. */
function checkResult(value, name) {
  const {Value} = values();
  if (value instanceof Value) return value;
  const shown = value == null ? 'null' : Array.isArray(value) ? `[${value.join(', ')}]` : String(value);
  throw `Invalid return value for custom function "${name}": ${shown} is not a sass.Value.`;
}

/** Calls a function, and gives `answer` what the native half gets, now or later. */
function call(compile, question, answer) {
  const [signature, run] = compile.functions[question.number];
  const name = signature.slice(0, signature.indexOf('('));
  const {readValues, writeValue} = values();
  const fail = (error, isRejected) => answer(noted(compile, error, isRejected));
  let lists;
  const finish = value => {
    try {
      const parts = writeValue(checkResult(value, name), lists, compile.context);
      answer(undefined, undefined, undefined, undefined, undefined, parts);
    } catch (error) {
      fail(error, true);
    }
  };
  let result;
  try {
    const given = readValues(question.values, compile.context);
    lists = given.lists;
    result = run(given.values);
  } catch (error) {
    return fail(error, false);
  }
  if (!(result instanceof Promise)) return finish(result);
  if (!compile.isSync) return result.then(finish, error => fail(error, true));
  const where = 'Promises may only be returned for sass.compileAsync() and sass.compileStringAsync().';
  fail(`Invalid return value for custom function "${name}":\n${where}`, true);
}

/** Finds what a `pkg:` URL stands for, and gives `answer` what the native half gets. */
function findPackage(importer, question, answer) {
  let looked = false;
  const from = () => {
    looked = true;
    return question.containing;
  };
  try {
    const {url, isExact} = findInPackages(importer, question, from);
    answer(undefined, url, undefined, undefined, looked, undefined, isExact);
  } catch (error) {
    answer(describe(error, false), undefined, undefined, undefined, looked);
  }
}

/** Asks an importer, and gives `answer` what the native half gets, now or later. */
function ask(compile, question, answer) {
  if (question.kind === 'call') return call(compile, question, answer);
  const importer = compile.importers[question.number];
  if (importer instanceof NodePackageImporter) return findPackage(importer, question, answer);
  let looked = false;
  const fail = (error, isRejected) => answer(noted(compile, error, isRejected), undefined, undefined, undefined, looked);
  const finish = result => {
    try {
      if (question.kind === 'load') return answer(undefined, ...checkLoaded(result));
      const check = question.kind === 'canonicalize' ? checkUrl : checkFile;
      const url = check(result, question.kind === 'canonicalize' ? 'canonicalize' : question);
      answer(undefined, url, undefined, undefined, looked);
    } catch (error) {
      fail(error, true);
    }
  };
  let result;
  try {
    if (question.kind === 'load') {
      result = importer.load(new URL(question.url));
    } else {
      const containing = question.containing;
      result = importer[question.kind](question.url, {
        fromImport: question.fromImport,
        get containingUrl() {
          looked = true;
          return containing === undefined ? null : new URL(containing);
        },
      });
    }
  } catch (error) {
    return fail(error, false);
  }
  if (!(result instanceof Promise)) return finish(result);
  if (!compile.isSync) return result.then(finish, error => fail(error, true));
  const which = question.kind === 'findFileUrl' ? 'synchron' : 'synchronous';
  fail(`The ${question.kind}() function can't return a Promise for ${which} compile functions.`, true);
}

module.exports = {ask};

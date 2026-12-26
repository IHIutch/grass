// What importers answer to the questions of a compile.
const {syntaxOf} = require('./options.cjs');

/** What an error of an importer says. Dart Sass tells apart one that was thrown and a rejected promise. */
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

/** Asks an importer, and gives `answer` what the native half gets, now or later. */
function ask(compile, question, answer) {
  const importer = compile.importers[question.importer];
  let looked = false;
  const fail = (error, isRejected) => answer(describe(error, isRejected), undefined, undefined, undefined, looked);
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

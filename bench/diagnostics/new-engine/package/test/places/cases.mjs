// Compiles in the same way wherever it runs: in Node.js, in a browser and in a
// Cloudflare Worker, with `sass` and with this package.

/** An importer for files in memory: an object with texts by path. */
export function memory(files, later) {
  const answer = later ? async value => (await later(), value) : value => value;
  return {
    canonicalize(url) {
      const wanted = decodeURI(new URL(url, 'm:/').pathname).replace(/^\/|\/$/g, '');
      const [, directory, name] = /^(.*\/)?([^/]*)$/.exec(wanted);
      const names = [name, `_${name}`].flatMap(name => [name, `${name}.scss`, `${name}.sass`, `${name}.css`]);
      const found = [...names, `${name}/_index.scss`, `${name}/index.scss`].map(name => (directory ?? '') + name).find(name => Object.hasOwn(files, name));
      return answer(found === undefined ? null : new URL(`m:/${found}`));
    },
    load: ({pathname, href}) =>
      answer({contents: files[decodeURI(pathname).slice(1)], syntax: href.endsWith('.sass') ? 'indented' : 'scss', sourceMapUrl: new URL(href)}),
  };
}

/** A whole project: all of the result, and what it says. */
export async function project(sass, files, entry, later, more = {}) {
  const said = [];
  const logger = {warn: (text, {stack}) => said.push([text, stack]), debug: text => said.push(text)};
  const options = {importers: [memory(files, later)], sourceMap: true, logger, ...more};
  const compile = later ? sass.compileStringAsync : sass.compileString;
  const {css, loadedUrls, sourceMap} = await compile(entry, options);
  return JSON.stringify({css, loadedUrls: loadedUrls.map(String), sourceMap, said});
}

const pause = () => new Promise(resolve => setTimeout(resolve, 0));

/** What someone gets: a text, or an error. */
async function look(run) {
  const printed = [];
  const {error} = console;
  console.error = (...all) => printed.push(all.join(' '));
  try {
    const result = await run();
    // `sass` has these in another order.
    const {css, sourceMap, loadedUrls} = result ?? {};
    return JSON.stringify([css === undefined ? result : {css, sourceMap, loadedUrls}, printed]);
  } catch (e) {
    return JSON.stringify([e.message, e.sassMessage, e.sassStack, e.span?.url?.href, e.span?.text, printed]);
  } finally {
    console.error = error;
  }
}

/** All cases, by name. The second is the project USWDS, see files.mjs. */
export async function results(sass, {files, entry: uswds}) {
  const all = {};
  const add = async (name, run) => (all[name] = await look(run));
  await add('USWDS', () => project(sass, files, uswds));
  // Otherwise the comparison would be one of errors.
  if (!all.USWDS.includes('.usa-accordion')) throw new Error(`USWDS doesn't compile: ${all.USWDS.slice(0, 1000)}`);
  await add('USWDS, compressed', () => project(sass, files, uswds, undefined, {style: 'compressed'}));
  const theme = color => uswds.replace('with (', `with ($theme-color-primary: "${color}", `).replace('"uswds"', '"usa-button"');
  await add('three at once', () =>
    Promise.all([
      project(sass, files, theme('red-50v'), () => undefined),
      project(sass, {...files, 'a.scss': 'a { b: c; }'}, '@use "a"; @warn "one";', pause),
      project(sass, files, theme('nope-50v'), () => undefined).catch(e => e.message),
    ]),
  );

  // Texts and messages, with and without a URL.
  const own = {'x/_y.scss': '@warn "from y"; @mixin fail { a { b: 1px + 1s; } }', '_z.scss': 'a { b: $nope; }'};
  const sources = {
    error: 'a {\n  b: $c;\n}',
    'nothing found': '@use "nope";',
    'warnings and an error in a file': '@use "x/y"; @debug "d"; @warn "w"; a { b: (1/2); } @include y.fail;',
    'an error in a file': '@use "z";',
    'characters': 'a { b: "é😀"; c: d }',
  };
  for (const [name, source] of Object.entries(sources)) {
    for (const url of [undefined, 'file:///a/b.scss', 'u:x', 'm:/x/b.scss', 'https://example.org/a%20b/c.scss']) {
      await add(`${name}, url ${url}`, () => sass.compileString(source, {url: url && new URL(url), importers: [memory(own)], sourceMap: true}));
      await add(`${name}, url ${url}, later`, () => sass.compileStringAsync(source, {url: url && new URL(url), importers: [memory(own, pause)]}));
    }
    // One on the server of the page.
    const page = globalThis.location?.href;
    if (page) await add(`page, ${name}`, () => sass.compileString(source, {url: new URL('/a/b.scss', page), importers: [memory(own)]}));
    if (name !== 'nothing found') await add(`${name}, silent`, () => sass.compileString(source, {importers: [memory(own)], logger: sass.Logger.silent}));
  }
  const fail = () => {
    throw new Error('boom');
  };
  await add('an importer that fails', () => sass.compileString('@use "a"', {importers: [{canonicalize: fail, load: fail}]}));
  await add('an importer that rejects', () => sass.compileStringAsync('@use "a"', {importers: [{canonicalize: async () => fail(), load: fail}]}));
  await add('an unknown deprecation', () => sass.compileString('a{b:c}', {silenceDeprecations: ['nope', {id: 5}]}).css);
  await add('functions', async () => {
    const seen = [];
    const functions = {
      'number($x)': ([x]) => (seen.push(x.assertNumber().value), new sass.SassNumber(x.assertNumber().value * 2, 'px')),
      'list($x...)': ([x]) => (seen.push(String(x)), x.asList.get(1)),
      'color($x)': ([x]) => x.assertColor().change({lightness: 20, space: 'hsl'}),
    };
    const {css} = sass.compileString('a { b: number(-0.0 + 1.5); c: list(a, "b", red); d: color(#abc); e: number(calc(infinity)); }', {functions});
    const later = Object.fromEntries(Object.entries(functions).map(([name, run]) => [name, async all => (await pause(), run(all))]));
    const second = await sass.compileStringAsync('a { b: number(random(1)); c: list(a, number(2), red); d: color(#abc); }', {functions: later});
    return [css, second.css, seen];
  });
  await add('compilers', async () => {
    const [now, later] = [sass.initCompiler(), await sass.initAsyncCompiler()];
    const css = [now.compileString('a{b:c}').css, (await later.compileStringAsync('a{b:c}')).css, now.compileString('a{b:d}').css];
    now.dispose();
    await later.dispose();
    return css;
  });
  await add('random', () => {
    const numbers = [1, 2, 3].map(() => sass.compileString('a{b:random()}').css);
    return new Set(numbers).size;
  });
  await add('compile()', () => sass.compile('a.scss'));
  await add('compileAsync()', () => sass.compileAsync('a.scss'));
  // `sass` also exports a few that end in `_` and are its own, and `load`.
  await add('names', () => Object.keys(sass).filter(name => sass[name] !== undefined && !/_$|^(load|default)$/.test(name)).sort());
  return all;
}

/** What only this package has to do: say what lacks files, and go on after a crash. Returns what is wrong. */
export async function checks(sass, {files, entry}) {
  const wrong = [];
  // `sass` would need many seconds for this one.
  if ((await project(sass, files, entry, () => undefined)) !== (await project(sass, files, entry))) wrong.push('USWDS with promises');
  try {
    wrong.push(`NodePackageImporter: ${new sass.NodePackageImporter()}`);
  } catch ({message}) {
    if (!message.includes('without a filesystem')) wrong.push(`NodePackageImporter: ${message}`);
  }
  const lacks = {loadPaths: {loadPaths: ['a']}, findFileUrl: {importers: [{findFileUrl: () => null}]}};
  for (const [name, options] of Object.entries(lacks)) {
    for (const compile of [sass.compileString, sass.compileStringAsync]) {
      const message = await Promise.try(() => compile('a{b:c}', options)).then(() => 'no error', e => e.message);
      if (!message.includes(name) || !message.includes('only available in Node.js')) wrong.push(`${name}: ${message}`);
    }
  }
  const deep = '@function f($n) { @return if($n == 0, 0, f($n - 1) + 1); } a { b: f(1000000); }';
  const options = {silenceDeprecations: ['if-function']};
  for (const compile of [sass.compileString, sass.compileStringAsync]) {
    const message = await Promise.try(() => compile(deep, options)).then(() => 'no error', e => e.message);
    if (message === 'no error') wrong.push(`endless recursion: ${message}`);
    const {css} = await compile('a{b:c}');
    if (css !== 'a {\n  b: c;\n}') wrong.push(`after a crash: ${css}`);
  }
  // A function that compiles, now and later.
  const inner = text => new sass.SassString(text.replace(/[^\d]/g, ''), {quotes: false});
  const nested = sass.compileString('a{b:f()}', {functions: {'f()': () => inner(sass.compileString('a{b:12}').css)}}).css;
  const run = async () => inner((await sass.compileStringAsync('a{b:12}')).css);
  const later = (await sass.compileStringAsync('a{b:f()}', {functions: {'f()': run}})).css;
  for (const css of [nested, later]) if (!css.includes('b: 12')) wrong.push(`nested: ${css}`);
  return wrong;
}

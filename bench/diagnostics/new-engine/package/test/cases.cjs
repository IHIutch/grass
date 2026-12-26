// What the comparison with Dart Sass does: a name and a function that gets the
// package. All of them run in a directory with the files below.
const fs = require('node:fs');
const {pathToFileURL} = require('node:url');

const files = {
  'a.scss': '@use "b";',
  '_b.scss': 'x{y:z}',
  'two/_c.scss': '',
  'two/c.scss': '',
  'bad.scss': Buffer.from([97, 32, 123, 98, 58, 32, 0xff, 125]),
  'use-bad.scss': '@use "bad";',
  'char.scss': 'a{b:"\ufffd"}',
  'Case/_File.scss': 'x{y:1}',
  'dir/x/keep': '',
  'sp ace/_f é.scss': 'x{y:2}',
  "_a'b (c)[1].scss": '$a:1;x{y:z}',
  'é.scss': 'x{y:z}',
  '_hidden.scss': 'x{y:z}',
  'parts/_index.scss': 'x{y:index}',
  'parts/_index.import.scss': 'x{y:for-import}',
  'parts/_one.import.scss': 'x{y:one-import}',
  'parts/_one.scss': 'x{y:one}',
  'parts/_one.css': 'x{y:css}',
  'parts/only.css': 'x{y:css}',
  'parts/_lines.sass': 'x\n  y: sass',
  'crlf.scss': '\ufeffa{b:c}\r\nd{e:f}\r\n',
};

const own = more => ({canonicalize: url => new URL(`u:${url}`), load: () => ({contents: '', syntax: 'scss'}), ...more});
const thrown = {
  error: () => new Error('boom'),
  lines: () => new Error('boom\nmore'),
  typeError: () => new TypeError('boom'),
  rangeError: () => new RangeError('boom'),
  syntaxError: () => new SyntaxError('boom'),
  emptyError: () => new Error(''),
  system: () => {
    try {
      fs.readFileSync('/nope');
    } catch (error) {
      return error;
    }
  },
  string: () => 'boom',
  emptyString: () => '',
  number: () => 5,
  fraction: () => -0.5,
  large: () => 1e21,
  boolean: () => true,
  symbol: () => Symbol('q'),
  bigint: () => 5n,
  array: () => [1, 2],
  object: () => ({a: 'q'}),
  withMessage: () => ({message: 'q'}),
  withText: () => ({toString: () => 'text'}),
  function: () => () => 1,
  bare: () => Object.create(null),
  null: () => null,
  undefined: () => undefined,
};
const odd = [5, 's', {}, [], null, undefined, true, new Date(0), new Map(), new Uint8Array(1), 5n, Symbol('a'), () => {}];

module.exports = directory => {
  const url = file => pathToFileURL(`${directory}/${file}`);
  const here = {loadPaths: ['.']};
  const cases = [];
  const add = (name, run) => cases.push({name, run});
  const text = (source, options) => add(`${source} ${shown(options)}`, sass => sass.compileString(source, options));
  const shown = options => require('node:util').inspect(options, {depth: 3, breakLength: Infinity}).slice(0, 150);
  const later = (source, options) => add(`later ${source} ${shown(options)}`, sass => sass.compileStringAsync(source, options));
  const file = (path, options) => {
    add(`file ${path} ${shown(options)}`, sass => sass.compile(path, options));
    add(`later file ${path} ${shown(options)}`, sass => sass.compileAsync(path, options));
  };

  // Files.
  for (const path of ['nope.scss', 'a.scss', 'A.scss', 'bad.scss', 'use-bad.scss', 'char.scss', '_hidden.scss', 'crlf.scss']) file(path);
  for (const path of ['two/../a.scss', 'two/../nope.scss', 'nope.scss']) file(`${directory}/${path}`);
  file('../nope.scss');
  for (const path of ['parts/_lines.sass', 'parts/only.css', 'sp ace/_f é.scss']) file(path, {sourceMap: true});
  file('a.scss', {sourceMap: true, sourceMapIncludeSources: true});
  text('@use "nope"', here);
  text('@use "hidden"', here);
  text('@use "c"', {loadPaths: ['two']});
  text('@use "two/c"', {loadPaths: ['nope', '.']});
  text('@use "c"', {loadPaths: ['../' + directory.split('/').pop() + '/two']});
  for (const path of ['case/file', 'b?x', 'two/../b', './b', 'b.scss', '_b', 'dir/x', 'dir', `${directory}/b`, 'c:/b', '//b', 'parts/', 'b/']) {
    text(`@use "${path}" as q`, here);
  }
  for (const path of ['parts', 'parts/one', 'parts/one.scss', 'parts/one.css', 'parts/only', 'parts/lines', 'parts/_one', 'sp%20ace/f é', 'sp ace/f é', "a'b (c)[1]", 'é']) {
    text(`@use "${path}" as q`, here);
    text(`@import "${path}"`, {...here, quietDeps: true, silenceDeprecations: ['import']});
  }
  for (const options of [undefined, {url: url('x/y.scss')}, {url: new URL('u:x')}, here]) {
    text(`@use "${directory}/b"`, options);
    text(`@use "${url('b')}"`, options);
  }
  text('@use "b"', {url: url('q.scss').href});
  text('@use "b"', {url: url('q.scss'), importers: [own({canonicalize: () => null})]});
  for (const [name, path] of [['SASS_PATH', 'two:Case'], ['no SASS_PATH', '']]) {
    add(name, sass => {
      process.env.SASS_PATH = path;
      try {
        return sass.compileString(path ? '@use "file"' : '@use "b"');
      } finally {
        delete process.env.SASS_PATH;
      }
    });
  }

  // Arguments.
  for (const options of [null, {}, {style: 'nested'}, {style: 'compressed'}, {syntax: 'sass'}, {syntax: 'css'}, {url: 'u:x'}]) text('a{b:c}', options);
  text('a\n  b: c', {syntax: 'indented'});
  for (const importer of [null, {}, {findFileUrl() {}, canonicalize() {}, load() {}}, {canonicalize() {}}, {load() {}}]) {
    text('a{b:c}', {importers: [importer]});
    if (importer) text('a{b:c}', {importer, url: new URL('u:x')});
  }
  for (const nonCanonicalScheme of ['', 'U', 'u:', 'u', 5, ['u', 'V']]) text('a{b:c}', {importers: [own({nonCanonicalScheme})]});
  text('a{b:"é"}', {charset: false});
  text(`/*! ${'x'.repeat(40)} */ a{b:"é"} d{e:f}`, {sourceMap: true, style: 'compressed', charset: false});
  for (const style of ['expanded', 'compressed']) {
    for (const charset of [true, false]) text('a{b:"é"}', {sourceMap: true, style, charset});
    text('', {sourceMap: true, style});
  }
  text('a{b:"é"}', {sourceMap: true, sourceMapIncludeSources: true});
  text('a{b:c}', {sourceMapIncludeSources: true});
  text('@use "é"; c{d:e}', {...here, sourceMap: true, sourceMapIncludeSources: true, url: url('x y.scss')});
  text('a{b:c}', {url: new URL('file:///x%20y/é.scss'), sourceMap: true});
  text('a{b:c}', {url: 'FILE:///x y/é.scss', sourceMap: true});

  // Importers.
  for (const [name, make] of Object.entries(thrown)) {
    const fail = () => {
      throw make();
    };
    for (const importer of [own({canonicalize: fail}), own({load: fail}), {findFileUrl: fail}]) {
      add(`throws ${name} ${Object.keys(importer)}`, sass => sass.compileString('@use "x"', {importers: [importer]}));
      add(`later throws ${name}`, sass => sass.compileStringAsync('@use "x"', {importers: [importer]}));
    }
    const importers = [own({canonicalize: () => Promise.reject(make())})];
    add(`rejects ${name}`, sass => sass.compileStringAsync('@use "x"', {importers}));
  }
  for (const value of odd) {
    const later = async () => value;
    const say = `${typeof value} ${String(value)}`;
    for (const [name, importer] of Object.entries({
      canonicalize: own({canonicalize: () => value}),
      find: {findFileUrl: () => value},
      load: own({load: () => value}),
      contents: own({load: () => ({contents: value, syntax: 'scss'})}),
      syntax: own({load: () => ({contents: '', syntax: value})}),
      sourceMapUrl: own({load: () => ({contents: '', syntax: 'scss', sourceMapUrl: value})}),
    })) {
      add(`${name} ${say}`, sass => sass.compileString('@use "x"', {importers: [importer]}));
    }
    add(`later canonicalize ${say}`, sass => sass.compileStringAsync('@use "x"', {importers: [own({canonicalize: later})]}));
    add(`later load ${say}`, sass => sass.compileStringAsync('@use "x"', {importers: [own({load: later})]}));
  }
  for (const importer of [own({canonicalize: async () => new URL('u:x')}), own({load: async () => null}), {findFileUrl: async () => null}]) {
    text('@use "x"', {importers: [importer]});
    later('@use "x"', {importers: [importer]});
  }
  text('@import "C:/orange"', {importers: [own({canonicalize: url => new URL(`u:${url}`)})]});
  later('@use "x"', {importers: [own({canonicalize: () => ({then: next => next(new URL('u:x'))})})]});
  later('@use "x"', {importers: [{findFileUrl: async () => url('b')}]});
  text('@use "x"', {importers: [{findFileUrl: () => new URL('u:x')}]});
  text('@use "x"', {importers: [{findFileUrl: () => url('nope')}, here]});
  add('not absolute', sass => {
    const load = () => ({contents: '', syntax: 'scss', sourceMapUrl: 'a/b'});
    return sass.compileString('@use "x"', {importers: [own({load})]});
  });
  for (const sourceMapUrl of ['u:y', new URL('u:y'), 'file:/x', 'U:x y']) {
    const load = () => ({contents: 'a{b:c}', syntax: 'scss', sourceMapUrl});
    text('@use "x"', {sourceMap: true, sourceMapIncludeSources: true, importers: [own({load})]});
  }
  text('@use "x"', {sourceMap: true, sourceMapIncludeSources: true, importers: [own({load: () => ({contents: 'a{b:"é %"}', syntax: 'scss'})})]});
  for (const source of ['@use "x"', '@import "x"', '@use "k:x" as q', '@use "x/../y"', '@use "é y" as q']) {
    for (const options of [{}, {url: url('q.scss')}, {url: new URL('u:a/b')}]) {
      add(`asks ${source} ${shown(options)}`, sass => {
        const asked = [];
        const importer = own({
          nonCanonicalScheme: 'k',
          canonicalize(url, context) {
            asked.push([url, context.fromImport, String(context.containingUrl)]);
            return new URL('u:found');
          },
          load(url) {
            asked.push([url instanceof URL, url.href]);
            return {contents: 'x{y:z}', syntax: 'scss'};
          },
        });
        sass.compileString(source, {...options, importers: [importer], logger: sass.Logger.silent});
        return asked;
      });
    }
  }

  // Deprecations.
  const chosen = {
    unknown: () => ['nope'],
    one: () => 'import',
    object: () => [{id: 'zz'}],
    number: () => [5],
    user: () => ['user-authored'],
    obsolete: () => ['mixed-decls'],
    dartSass2: sass => sass.deprecations.dartSass2,
    version: sass => new sass.Version(1, 90, 0),
    future: sass => [new sass.Version(9, 0, 0)],
    difference: () => ({include: ['import', 'slash-div'], exclude: ['slash-div']}),
    missing: () => ({include: ['import'], exclude: ['slash-div']}),
    empty: () => ({}),
    five: () => 5,
    known: sass => [sass.deprecations.import, 'slash-div'],
  };
  for (const option of ['fatalDeprecations', 'silenceDeprecations', 'futureDeprecations']) {
    for (const [name, make] of Object.entries(chosen)) {
      if (option !== 'fatalDeprecations' && ['version', 'future', 'dartSass2', 'difference', 'missing', 'empty'].includes(name)) continue;
      add(`${option} ${name}`, sass => sass.compileString('a{b: (1/2)}', {[option]: make(sass)}));
    }
  }
  add('all options about deprecations', sass =>
    sass.compileString('@warn "x"; a{b:c}', {
      fatalDeprecations: [new sass.Version(9, 0, 0), 'nope'],
      silenceDeprecations: ['zz', 'mixed-decls', 'import'],
      futureDeprecations: ['import'],
    }),
  );
  add('list of deprecations', ({deprecations}) =>
    Object.values(deprecations).map(one => [one.id, one.status, one.description, `${one.deprecatedIn}`, `${one.obsoleteIn}`]),
  );
  for (const parts of [[1, 2, 3], [-1, 2, 3], [1, 2, -3]]) add(`Version ${parts}`, ({Version}) => String(new Version(...parts)));
  for (const version of ['1.2', 'x', '1.2.3']) add(`parse ${version}`, ({Version}) => String(Version.parse(version)));

  // Messages.
  const noisy = '@warn "x"; @debug "y"; @mixin m {@warn "in"} @include m; a{b: (1/2)}';
  for (const options of [{}, {alertColor: true}, {alertAscii: true}, {url: url('q.scss')}, {logger: {}}, {logger: {warn() {}}}, {logger: {debug() {}}}]) {
    text(noisy, options);
    text('a{b: $c}', options);
    text('a{b: 1px + 1s}', options);
  }
  text('@use "nope"', {alertColor: true, silenceDeprecations: ['nope']});
  for (const options of [{}, {url: url('q.scss')}]) {
    const span = at => at && [String(at.url), at.text, at.context, at.start, at.end].map(one => (one?.line === undefined ? one : [one.line, one.column, one.offset]));
    add(`logger ${shown(options)}`, sass => {
      const said = [];
      const logger = {
        warn(message, more) {
          const {deprecation, deprecationType, stack} = more;
          const isKnown = deprecationType === null || deprecationType === sass.deprecations[deprecationType.id];
          said.push([message, Object.keys(more), deprecation, isKnown, span(more.span), stack]);
        },
        debug: (message, more) => said.push([message, Object.keys(more), span(more.span)]),
      };
      sass.compileString(noisy, {...options, logger});
      return said;
    });
    add(`error ${shown(options)}`, sass => {
      try {
        sass.compileString('a{\n  b: $c}', options);
      } catch (error) {
        return [error.sassStack, span(error.span), String(error), Object.keys(error), JSON.stringify(Object.keys({...error}))];
      }
    });
  }
  const many = 'a{b: (1/2); c: (1/3); d: (1/4); e: (1/5); f: (1/6); g: (1/7); h: (1/8)}';
  for (const verbose of [true, false]) text(many, {verbose});

  // Compilers.
  add('compiler', sass => {
    const compiler = sass.initCompiler();
    const {css} = compiler.compileString('a{b:c}');
    return [css, compiler.compile('a.scss').css, compiler.dispose(), compiler.dispose(), compiler instanceof sass.Compiler];
  });
  add('new Compiler', sass => new sass.Compiler());
  add('new AsyncCompiler', sass => new sass.AsyncCompiler());
  add('disposed', sass => {
    const compiler = sass.initCompiler();
    compiler.dispose();
    return compiler.compileString('a{b:c}');
  });
  add('later disposed', async sass => {
    const compiler = await sass.initAsyncCompiler();
    const compile = compiler.compileStringAsync('a{b:c}');
    const end = compiler.dispose();
    let isThrown = false;
    try {
      compiler.compileStringAsync('a{b:c}').catch(() => {});
    } catch {
      isThrown = true;
    }
    return [isThrown, await end, (await compile).css];
  });
  return cases;
};
module.exports.files = files;

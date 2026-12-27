// What the comparison with Dart Sass does: a name and a function that gets the
// package. All of them run in a directory with the files below.
const fs = require('node:fs');
const path = require('node:path');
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
  file('TWO/nope.scss');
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
  // Node.js writes `%7E` for it, and Dart Sass the character.
  for (const source of ['@use "b"', 'a{b: $c}']) {
    text(source, {url: url('~q.scss'), sourceMap: true});
    text(source, {url: new URL('u:a%7Eb'), importer: own({canonicalize: () => null})});
  }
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

  // Packages. Each has a `package.json` and files, whose names have the path in them.
  const inPackages = (name, manifest, names, sources, files = {}) => {
    const root = `packages/${name.replaceAll(/\W+/g, '-')}`;
    const all = {'package.json': typeof manifest === 'string' ? manifest : JSON.stringify(manifest)};
    for (const file of names) all[file] = `x{y:"${file}"}`;
    for (const [file, content] of Object.entries(all)) {
      if (content === 'null') continue;
      const at = path.join(directory, root, 'node_modules/p', file);
      fs.mkdirSync(path.dirname(at), {recursive: true});
      fs.writeFileSync(at, content);
    }
    for (const source of sources.map(url => (url.startsWith('@') ? url : `@use "${url}" as q`))) {
      add(`package ${name} ${source}`, sass => {
        const logger = sass.Logger.silent;
        const importers = [new sass.NodePackageImporter(path.normalize(root))];
        const run = (more = {}) => sass.compileString(source, {importers, logger, ...more});
        return run(files);
      });
    }
  };
  const both = path => [`pkg:p${path}`, `@import "pkg:p${path}"`];
  const plain = ['a.scss', '_b.scss', '_index.scss', 'sub/_index.scss', 'sub/c.css', 'sub/_d.sass'];
  inPackages('without exports', {}, plain, ['', '/a', '/a.scss', '/b', '/_b', '/sub', '/sub/', '//sub', '/sub/c', '/sub/d', '/nope'].flatMap(both));
  inPackages('nothing in it', {}, [], ['pkg:p', 'pkg:p/a', 'pkg:other', 'pkg:@p', 'pkg:@p/a', 'pkg:.p', 'pkg:p%5cq', 'pkg:p%25']);
  const addresses = ['pkg:', 'pkg:/p', 'pkg://p', 'pkg://p/a', 'pkg://a:b@p/c', 'pkg://A:80/p', 'pkg:p?a', 'pkg:p#a', 'pkg:p/a?', 'pkg:p/../p/a'];
  inPackages('addresses', {}, plain, [...addresses, 'PKG:p/a', 'pkg:P/a', 'pkg:%70/%61', 'pkg:./p', 'other:p', 'p']);
  for (const manifest of ['', '{', '[]', '5', '"a"', 'true', '{"exports": null}', '\ufeff{}', 'null']) inPackages(`manifest ${manifest} ${manifest.length}`, manifest, plain, ['pkg:p', 'pkg:p/a']);
  const doubled = ['a.scss', '_a.scss', 'a.import.scss', '_index.scss', 'b.js'];
  for (const field of ['sass', 'style']) {
    for (const value of ['a.scss', './a.scss', '_a.scss', 'nope.scss', 'b.js', 5, null, '../p/a.scss']) inPackages(`${field} ${value} ${typeof value}`, {[field]: value}, doubled, both(''));
  }
  inPackages('both fields', {sass: 'a.scss', style: '_index.scss'}, doubled, ['pkg:p']);
  inPackages('fields and other exports', {exports: {'./b': './b.js'}, sass: 'a.scss'}, doubled, ['pkg:p', 'pkg:p/b', 'pkg:p/a.scss']);
  const targets = [
    ...['./a.scss', './_a.scss', './nope.scss', './b.js', 'a.scss', '/a.scss', '../p/a.scss', './x/../a.scss', './%61.scss', './a', '', './*.scss'],
    ...[5, true, null, [], ['./a.scss'], [null, './a.scss'], {}, {sass: './a.scss'}, {style: './a.scss'}, {default: './a.scss'}, {node: './b.js'}],
    ...[{default: './b.js', sass: './a.scss'}, {sass: null, style: './a.scss'}, {sass: {node: './b.js', default: ['./a.scss']}}, {sass: {}, style: './a.scss'}],
  ];
  for (const target of targets) {
    const name = JSON.stringify(target);
    inPackages(`main ${name}`, {exports: target}, doubled, both(''));
    inPackages(`dot ${name}`, {exports: {'.': target}}, doubled, both(''));
    inPackages(`path ${name}`, {exports: {'./q': target}}, doubled, [...both('/q'), 'pkg:p/q.scss', 'pkg:p/a']);
    inPackages(`pattern ${name}`, {exports: {'./q/*': target}}, doubled, ['pkg:p/q/a', 'pkg:p/q/', 'pkg:p/q/a.scss']);
  }
  const lists = [
    {'./q.scss': './a.scss', './_q.scss': './_index.scss'},
    {'./q.scss': './a.scss', './q.sass': './a.scss'},
    {'./q/index.scss': './a.scss'},
    {'./q/_index.scss': './a.scss', './q': null},
    {'./_index': './a.scss'},
    {'./index.scss': './a.scss', '.': null},
    {'./_index.css': './a.scss', './index.scss': './_a.scss'},
    {'.': './a.scss', sass: './a.scss'},
    {'./q*': './a.scss', './q/*': './nope.scss', './*': './*.scss'},
    {'./q/*.scss': './*.scss', './q/*': './_*.scss', './q/a*': './nope/*'},
    {'./*/*': './a.scss', './**': './a.scss'},
    {'./*': './sub/*/*.scss', './q/*': null},
    {'./é q': './a.scss', './a[1]': './a.scss', './a+b,c': './a.scss', './%C3%A9%20q': './_a.scss'},
  ];
  const asked = ['', '/q', '/_q', '/q.scss', '/q/a', '/q/_a', '/q/a.scss', '/q/index', '/a', '/index', '/é q', '/a[1]', '/a+b,c', '/a/b', '/a.b'];
  lists.forEach((exports, i) => inPackages(`exports ${i}`, {exports}, doubled, asked.map(path => `pkg:p${path}`)));
  for (const address of ['k:x', 'k:a/b', 'k://h', 'k://h/z?q', 'k:very/long/path/to/what', 'x', 'k:x?a/b']) {
    const canonicalize = address => new URL(/^k:|^x$/.test(address) ? 'u:deep/er/found' : address);
    const load = found => ({contents: found.href.endsWith('found') ? '@use "more"; @warn x' : '@warn y', syntax: 'scss'});
    add(`names ${address}`, sass => sass.compileString(`@use "${address}" as q`, {importers: [{canonicalize, load}]}));
  }
  inPackages('options', {sass: 'a.scss'}, doubled, ['pkg:p'], {sourceMap: true, url: url('packages/options/x.scss')});
  inPackages('from elsewhere', {sass: 'a.scss'}, doubled, ['pkg:p'], {url: url('two/x.scss')});
  inPackages('from no file', {sass: 'a.scss'}, doubled, ['pkg:p'], {url: 'u:x'});
  for (const value of [5, '', 'packages/options', `${directory}/packages/options`, Symbol('a'), {}, null, undefined, true]) {
    add(`packages of ${typeof value} ${String(value)}`, sass => sass.compileString('@use "pkg:p"', {importers: [new sass.NodePackageImporter(value)]}));
  }

  // What the stack of a message calls a file: each one warns, and has a mixin that fails.
  const talks = file => `@warn "${file}"; @mixin fail { b: 1px + 1s; } @mixin old { b: mix(red, blue); }`;
  const inNames = {
    'a/_local.scss': '@use "pkg:m/part"; @use "pkg:e/x"; @use "near"; @mixin fail { @include part.fail; } @warn "local";',
    'a/_near.scss': talks('near'),
    'a/_through.scss': '@use "../node_modules/m/part"; @use "pkg:m/more"; @warn "through";',
    'a/entry-main.scss': '@use "pkg:m" as q; a { @include q.old; @include q.fail; }',
    'a/entry-part.scss': '@use "pkg:m/part" as q; a { @include q.fail; }',
    'a/entry-import.scss': '@import "pkg:m/part", "pkg:e"; a { @include fail; }',
    'node_modules/m/package.json': '{"sass": "deep/_main.scss"}',
    'node_modules/m/deep/_main.scss': `@use "../part" as p; ${talks('main')}`,
    'node_modules/m/_part.scss': talks('part'),
    'node_modules/m/_more.scss': `@use "part" as p; @use "pkg:i" as i; ${talks('more')}`,
    'node_modules/e/package.json': '{"exports": {".": {"sass": "./src/_e.scss"}, "./x": "./src/_x.scss"}}',
    'node_modules/e/src/_e.scss': talks('e'),
    'node_modules/e/src/_x.scss': talks('x'),
    'node_modules/i/package.json': '{}',
    'node_modules/i/_index.scss': talks('index'),
    'node_modules/i/sub/_index.scss': talks('sub'),
  };
  for (const [file, text] of Object.entries(inNames)) {
    fs.mkdirSync(path.dirname(path.join(directory, 'names', file)), {recursive: true});
    fs.writeFileSync(path.join(directory, 'names', file), text);
  }
  const inA = file => url(`names/a/${file}`);
  const found = address => url(`names/node_modules/${address.replace(/^\w+:/, '').replace(/(\w+)$/, '_$1.scss')}`);
  const looks = (find, more) => ({
    canonicalize: (address, context) => (void context.containingUrl, find(address)),
    load: file => ({contents: fs.readFileSync(file, 'utf8'), syntax: 'scss'}),
    ...more,
  });
  const none = address => (address.startsWith('file:') ? new URL(address) : null);
  const ofK = address => (address.startsWith('k:') ? found(address) : none(address));
  /** Importers that answer for `pkg:` or `k:` URLs, and some that were asked before them. */
  const importersOf = {
    package: (sass, root) => [new sass.NodePackageImporter(root)],
    finder: () => [{findFileUrl: address => (address.includes(':') ? found(address) : null)}],
    'finder that looks': () => [{findFileUrl: (address, {containingUrl}) => (address.includes(':') || containingUrl === 5 ? found(address) : null)}],
    'looks at nothing': () => [looks(ofK)],
    looks: () => [looks(ofK, {nonCanonicalScheme: ['k', 'pkg']})],
    'only asks': () => [{...looks(ofK, {nonCanonicalScheme: 'k'}), canonicalize: ofK}],
    'asks after one that looks': () => [looks(none, {nonCanonicalScheme: ['k', 'pkg']}), {findFileUrl: address => (address.includes(':') ? found(address) : null)}],
    'asks before one that looks': () => [{findFileUrl: address => (address.includes(':') ? found(address) : null)}, looks(none, {nonCanonicalScheme: ['k', 'pkg']})],
    'package after one that looks at nothing': (sass, root) => [looks(none), new sass.NodePackageImporter(root)],
  };
  const entries = {
    'no url': {},
    'a file': {url: inA('entry.scss')},
    'another url': {url: 'u:x'},
    'an importer': {url: 'u:x/y', importer: {canonicalize: address => (address.startsWith('u:') ? inA(`_${address.slice(4)}.scss`) : null), load: looks(none).load}},
    'an importer for files': {url: inA('entry.scss'), importer: looks(none)},
    'a finder': {url: inA('entry.scss'), importer: {findFileUrl: address => inA(address)}},
  };
  const said = {silenceDeprecations: ['import']};
  const fails = '@use "$" as q; a { @include q.old; @include q.fail; }';
  const uses = address => fails.replace('$', address);
  for (const [who, make] of Object.entries(importersOf)) {
    const isPackage = who.startsWith('package');
    const sources = isPackage
      ? [...['pkg:m', 'pkg:m/part', 'pkg:e', 'pkg:e/x', 'pkg:i', 'pkg:i/sub'].map(uses), '@import "pkg:m/part", "pkg:i"; a { @include fail; }']
      : [...['k:m/part', 'pkg:m/more', 'k:e/src/x'].map(uses), '@import "k:m/part", "k:e/src/x"; a { @include fail; }'];
    for (const [from, more] of Object.entries(entries)) {
      for (const source of sources) {
        const options = sass => ({...said, ...more, importers: make(sass, 'names/a')});
        add(`calls ${who}, from ${from}: ${source}`, sass => sass.compileString(source, options(sass)));
        add(`later calls ${who}, from ${from}: ${source}`, sass => sass.compileStringAsync(source, options(sass)));
      }
    }
  }
  // A file that is loaded in several ways.
  const several = {
    'by its path and then': '@use "../node_modules/m/part" as p; @use "pkg:m/part" as q; a { @include q.fail; }',
    'and then by its path': '@use "pkg:m/part" as q; @use "../node_modules/m/part" as p; a { @include p.fail; }',
    'by two URLs': '@use "pkg:m/deep/../part" as p; @use "pkg:m/part" as q; a { @include q.fail; }',
    'by another file': '@use "local"; a { @include local.fail; }',
    'by another file and then': '@use "local"; @use "pkg:m/part" as q; a { @include q.fail; }',
    'through a path': '@use "through"; @use "pkg:m/more" as q; a { @include q.fail; }',
    'and as `u:`': '@use "near" as n; a { @include n.fail; }',
  };
  for (const [how, source] of Object.entries(several)) {
    for (const [from, more] of Object.entries({...entries, 'no url with a path': {loadPaths: ['names/a']}})) {
      add(`calls ${how}, from ${from}`, sass => sass.compileString(source, {...said, ...more, importers: [new sass.NodePackageImporter('names/a')]}));
    }
  }
  // URLs that only look relative to us, and one that only doesn't.
  const moved = {
    'a `file:` URL of a directory': [inA('../node_modules/i/sub').href, {loadPaths: ['.']}],
    'the same scheme in another directory': ['u:x', {importers: [{canonicalize: address => new URL(address.replace(/x$/, 'far/away')), load: () => ({contents: '@warn x', syntax: 'scss'})}]}],
    'a relative URL to another scheme': ['u:a/x', {importers: [{
      canonicalize: address => new URL(address.replace('u:a/y', 'v:b/z')),
      load: address => ({contents: address.href === 'u:a/x' ? '@use "y"' : '@warn y', syntax: 'scss'}),
    }]}],
  };
  for (const [how, [address, options]] of Object.entries(moved)) {
    add(`calls moved, ${how}`, sass => sass.compileString(`@use "${address}" as q`, options));
  }
  for (const entry of ['main', 'part', 'import']) {
    const options = sass => ({...said, importers: [new sass.NodePackageImporter()]});
    add(`calls from the file ${entry}`, sass => sass.compile(`names/a/entry-${entry}.scss`, options(sass)));
    add(`later calls from the file ${entry}`, sass => sass.compileAsync(`names/a/entry-${entry}.scss`, options(sass)));
  }

  // Functions.
  const call = (name, source, functions, options) => {
    const make = typeof functions === 'function' ? functions : () => functions;
    add(`call ${name}`, sass => sass.compileString(source, {...options, functions: make(sass)}));
    add(`later call ${name}`, sass => sass.compileStringAsync(source, {...options, functions: make(sass)}));
  };
  const once = 'a{b:foo()}';
  const signatures = ['', '()', 'foo', 'foo(arg)', 'foo(', '$foo()', ' foo()', 'foo() ', 'foo ()', 'foo($a, $a)', 'foo($a...', 'foo($a: <>)'];
  signatures.push('foo($a: 1', 'if($a)', 'red($a)', 'not()', 'url($a)', '--a()', 'foo($a){}', 'foo\n()', 'foo($a:$b)', 'FOO()', 'a.b()');
  signatures.push('foo($a..., $b)', 'foo($a...,)', 'expression()', 'foo($a:1/2)', 'f\\6f()', 'min($a)', 'type()', 'foo_bar()', 'foo($a: red)');
  for (const signature of signatures) call(`signature ${signature}`, 'a{b:foo() foo-bar()}', ({sassNull}) => ({[signature]: () => sassNull}));
  call('two of a name', 'a{b:foo-a()}', ({SassNumber}) => ({'foo-a()': () => new SassNumber(1), 'foo_a()': () => new SassNumber(2)}));
  for (const value of [5, null]) {
    call(`no function ${value}`, once, {'foo()': value});
    call(`no function ${value}, unused`, 'a{b:c}', {'foo()': value});
  }
  for (const functions of [5, null, 'x', [], true]) call(`functions ${functions}`, 'a{b:c}', functions);
  for (const [name, make] of Object.entries(thrown)) {
    const fail = () => {
      throw make();
    };
    call(`throws ${name}`, once, {'foo()': fail});
    add(`call rejects ${name}`, sass => sass.compileStringAsync(once, {functions: {'foo()': () => Promise.reject(make())}}));
  }
  for (const value of odd) {
    const say = `${typeof value} ${String(value)}`;
    call(`returns ${say}`, once, {'foo_a()': () => value, 'foo()': () => value});
    call(`returns ${say} later`, once, {'foo()': async () => value});
    call(`returns a list with ${say}`, once, ({SassList}) => ({'foo()': () => new SassList([value])}));
  }
  call('thenable', once, {'foo()': () => ({then: next => next(5)})});
  call('in a mixin', '@mixin m($a){b:foo($a)} a{@include m(1px)}', {'foo($a)': ([a]) => a.assertString('a')});
  call('counts', 'a{b:foo() foo()} c{d:foo()}', ({SassNumber}, n = 0) => ({'foo()': () => new SassNumber(++n)}));

  const math = '@use "sass:math"; @use "sass:list"; @use "sass:meta"; @use "sass:selector";';
  const values = ['null', 'true', 'false', '1.5', '-0.0', '1e-20', '1e21', '0.1 + 0.2', 'math.div(1px, 1em)', 'math.div(1px * 1in, 1s)', 'math.div(0, 0)'];
  values.push('calc(infinity * 1px)', 'math.div(1, 2)', '(1/2)', '(a 1/2)', '(1/2 3/4)', '(1px/2em c)', '"a\\"b"', "'a'", '"é\\a 😀"', 'a', '""', 'unquote("")');
  values.push('()', '[]', '(a,)', '[a,]', '(a, b)', '(a b)', '[a b]', 'list.slash(1, 2)', 'list.append((), 1)', '(a: b)', '(1px: (c d), "e": (f: 1/2))', '(a: (), b: [])');
  values.push('red', '#F00', '#ff0000', '#abcd', 'RED', 'rgb(255,0,0)', 'rgb(1.5 2.123456789 3)', 'rgba(1, 2, 3, 0.4)', 'transparent', 'hsl(-30 120% 50%)', 'hwb(400deg 1% 2%)');
  values.push('rgb(300 -1 2)', 'rgb(none 1 2)', 'hsl(none 1% 2%)', 'lab(50% 1 2 / 0.3)', 'lch(50% 1 2)', 'oklab(0.5 0.1 none)', 'oklch(50% 0.1 400)', 'rgb(1 2 3 / none)');
  values.push('color(srgb 0.1 0.2 0.3)', 'color(display-p3 1 none 0)', 'color(xyz 1 2 3)', 'color(xyz-d50 1 2 3)', 'color(rec2020 1 2 3)', 'color(prophoto-rgb 1 2 3)');
  values.push('color(a98-rgb 1 2 3)', 'color(srgb-linear 1 2 3)', 'color(display-p3-linear 1 2 3)', 'mix(red, #00f, 33%)', '(red, #F00, #00f)');
  values.push('calc(1px + 2%)', 'calc(1px + var(--a) * #{b c})', 'calc((1px + 2%) / (3vw - 1em))', 'clamp(1px, 2vw, 3px)', 'clamp(var(--a))', 'min(1px, 2vw, max(3em, 1%))');
  values.push('round(up, 1px, 2vw)', 'hypot(1px, 2vw)', 'meta.get-function("red")', 'meta.get-function("foo")', 'meta.get-mixin("m")', 'meta.get-module("math")', '&');
  for (const value of values) {
    const types = `meta.type-of(same(${value})) meta.type-of(${value})`;
    const all = `b:same(${value}); c:meta.inspect(same(${value})); d:${types}; e:same(${value})==${value}; f:list.separator(same(${value}))`;
    for (const style of ['expanded', 'compressed']) {
      const source = `${math} @function foo(){@return 1} @mixin m{} a{${all}}`;
      call(`same ${value} ${style}`, source.replace(value.startsWith('meta') || value === '()' ? /b:same.*?; / : /^/, ''), {'same($a)': ([a]) => a}, {style});
    }
    // What a program can see of it.
    const look = value => {
      if (value?.asList === undefined) return [value.operator, value.value, value.left && look(value.left), value.right && look(value.right)];
      const {text, hasQuotes, numeratorUnits, denominatorUnits, space, channelsOrNull, alpha, separator, hasBrackets, isTruthy} = value;
      const items = value.asList.toArray();
      const number = value.numeratorUnits && String(value.value);
      const more = value.arguments ? [value.name, ...value.arguments.map(look)] : items[0] === value ? [] : items.map(look);
      return [text, hasQuotes, number, numeratorUnits, denominatorUnits, space, channelsOrNull, alpha, separator, hasBrackets, isTruthy, value.realNull === null, more];
    };
    add(`look ${value}`, sass => {
      const seen = [];
      const functions = {'look($a...)': ([a]) => (seen.push(look(a)), sass.sassNull)};
      sass.compileString(`${math} @function foo(){@return 1} @mixin m{} a{b:look(${value})}`, {functions});
      return seen;
    });
  }
  call('names', 'a{b:foo(1, $x_y: 2, $z: 3); c: foo(1 2...); d: foo((1, 2)..., $k: 1)}', ({SassString}) => ({
    'foo($a...)': ([a]) => new SassString(`${a.separator}|${a.asList.join('|')}|${[...a.keywords].map(String).join('|')}`),
  }));
  call('defaults', 'a{b:foo(1); c:foo($c: 1, $a: 2); d: foo()}', ({SassList}) => ({'foo($a, $b: $a + 1px, $c: null)': args => new SassList(args)}));
  call('defaults that are plain', 'a{b:foo(1); c:foo($c: 1, $a: 2); d: foo()}', ({SassList}) => ({'foo($a, $b: 1px, $c: x)': args => new SassList(args)}));
  const unread = ({sassNull}) => ({'foo($a...)': () => sassNull, 'bar($a)': () => sassNull});
  const read = ({sassNull}) => ({'foo($a...)': ([a]) => (a.keywords, sassNull), 'bar($a)': ([a]) => ((a.keywords ?? a.asList.get(0).keywords), sassNull)});
  const outer = '@mixin m($r...){c:bar($r)} a{@include m($x:1)}';
  for (const source of ['a{b:foo($x:1)}', 'a{b:foo($x:1,$y:2)}', 'a{b:foo(1)}', outer, outer.replace('$r)}', '[$r])}')]) {
    call(`does not look at the names ${source}`, source, unread);
    call(`looks at the names ${source}`, source, read);
  }
  const keywords = `${math} a{b:meta.inspect(meta.keywords(foo($x: 1))); c:meta.inspect(foo($x: 1))}`;
  call('returns its arguments', keywords, {'foo($a...)': ([a]) => a});
  call('returns its arguments and looked', keywords, {'foo($a...)': ([a]) => (a.keywords, a)});
  call('returns the arguments of a mixin', `${math} @mixin m($r...){$q:foo($r);c:meta.inspect(meta.keywords($q))} a{@include m($x:1)}`, {'foo($a)': ([a]) => a});
  const make = {
    arguments: sass => new sass.SassArgumentList([new sass.SassNumber(1)], {x: new sass.SassNumber(2)}, ' '),
    list: sass => new sass.SassList([new sass.SassNumber(1), sass.sassTrue], {separator: '/', brackets: true}),
    'empty list': sass => new sass.SassList(),
    string: sass => new sass.SassString('a"\n\\b'),
    number: sass => new sass.SassNumber(1 / 3, {numeratorUnits: ['px', 'em'], denominatorUnits: ['s']}),
    color: sass => new sass.SassColor({red: 255, green: 0, blue: 0}),
    'color in between': sass => new sass.SassColor({red: 25.5, green: 0.1, blue: 0, alpha: 0.5}),
    'missing channel': sass => new sass.SassColor({lightness: null, a: 0.1, b: 0.2, alpha: null, space: 'oklab'}),
    'other space': sass => new sass.SassColor({x: 0.1, y: 0.2, z: 0.3, space: 'xyz-d65'}),
    sum: sass => sass.SassCalculation.calc(new sass.CalculationOperation('+', new sass.SassNumber(1, 'px'), new sass.SassNumber(2, 'px'))),
    text: sass => sass.SassCalculation.calc(new sass.CalculationOperation('*', new sass.SassString('var(--a)', {quotes: false}), new sass.CalculationInterpolation('b + c'))),
    minimum: sass => sass.SassCalculation.min([new sass.SassNumber(1, 'px'), new sass.SassNumber(1, 'vw')]),
    'simple minimum': sass => sass.SassCalculation.min([new sass.SassNumber(1, 'px'), new sass.SassNumber(1, 'in')]),
    clamp: sass => sass.SassCalculation.clamp(new sass.SassString('var(--a)', {quotes: false})),
    'units that do not match': sass => sass.SassCalculation.calc(new sass.CalculationOperation('+', new sass.SassNumber(1, 'px'), new sass.SassNumber(2, 's'))),
    function: sass => new sass.SassFunction('f($a)', ([a]) => a),
  };
  for (const [name, value] of Object.entries(make)) call(`makes ${name}`, `${math} a{b:foo(); c:meta.inspect(foo())}`, sass => ({'foo()': () => value(sass)}));

  // Values that a program keeps.
  for (const value of ['#F00', '(1/2 3/4)', 'meta.get-function("foo")', 'meta.get-mixin("m")', 'meta.get-module("math")']) {
    const uses = {f: 'meta.call(same($v))', i: 'meta.module-functions(same($v))'}[value.split('-')[1]?.[0]] ?? 'meta.inspect(same($v))';
    const source = `${math} @function foo(){@return 1} @mixin m{d:e} $v: ${value}; a{b:meta.inspect(${value.includes('mixin') ? '1' : uses}); c:same($v)==$v; @if ${value.includes('mixin')} {@include meta.apply(same($v))}}`;
    add(`keeps ${value}`, sass => {
      let kept;
      const functions = {'same($a)': ([a]) => (kept ??= a)};
      const first = sass.compileString(source, {functions}).css;
      try {
        return [first, sass.compileString(source, {functions}).css];
      } catch (error) {
        return [first, error instanceof sass.Exception, error.message.includes('not belong')];
      }
    });
  }
  for (const options of [{}, {silenceDeprecations: ['color-4-api']}, {fatalDeprecations: ['color-4-api']}]) {
    call(`old getter ${shown(options)}`, 'a{b:foo(red)}', ({SassNumber}) => ({'foo($a)': ([a]) => new SassNumber(a.red)}), options);
  }
  for (const color of ['red', '#abcdef80', 'hsl(120deg 20% 30%)', 'hwb(120deg 20% 30%)', 'rgb(1 2 none)', 'lab(50% 1 2)']) {
    for (const change of [{alpha: 0.5}, {alpha: undefined}, {}, {space: 'hsl'}, {alpha: 0.5, space: 'hwb'}, {alpha: 2}, {hue: undefined}]) {
      call(`changes ${color} ${shown(change)}`, `a{b:foo(${color})}`, () => ({'foo($a)': ([a]) => a.change(change)}));
    }
  }
  // Which deprecations it prints: the words around them differ.
  const colors = {red: 'red', hsl: 'hsl(1deg 2% 3%)', hwb: 'hwb(1deg 2% 3%)', missing: 'rgb(1 2 none)', lab: 'lab(50% 1 2)'};
  for (const [name, color] of Object.entries(colors)) {
    for (const change of [{alpha: 0.5}, {alpha: null}, {}, {red: 5}, {hue: 5}, {whiteness: 5}, {hue: 5, space: 'hsl'}, {red: null}]) {
      add(`deprecations of a changed ${name} ${shown(change)}`, sass => {
        const [{warn}, {write}] = [console, process.stderr];
        const seen = new Set();
        console.warn = process.stderr.write = text => String(text).replace(/\[([\w-]+)\]/, (_, id) => seen.add(id));
        try {
          const {css} = sass.compileString(`a{b:foo(${color})}`, {functions: {'foo($a)': ([a]) => a.change(change)}});
          return {css, seen: [...seen].sort()};
        } catch {
          return {seen: [...seen].sort()};
        } finally {
          console.warn = warn;
          process.stderr.write = write;
        }
      });
    }
  }
  add('old getter without a compile', ({SassColor}) => new SassColor({red: 1, green: 2, blue: 3}).green);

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

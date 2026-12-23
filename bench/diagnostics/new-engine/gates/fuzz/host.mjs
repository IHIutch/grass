// The functions and importers that Dart Sass gets when it compiles a case. They
// do exactly what those in `harness/src/host.rs` do for the engine.
import {createRequire} from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

/// For one compile of `files` in `dir`. `library` is the path of Dart Sass.
export function host(sass, library, files, dir) {
  const {OrderedMap} = createRequire(library.endsWith('/') ? library : library + '/')('immutable');
  const list = (items, separator) => new sass.SassList(items, {separator});
  let count = 0;
  const functions = {
    'next()': () => new sass.SassNumber(++count),
    'host-echo($value)': ([value]) => value,
    'host_pair($a, $long_name: 2px)': both => list(both, ' '),
    'host-rest($first, $rest...)': ([first, rest]) => list([first, ...rest.asList], ','),
    'host-names($rest...)': ([rest]) =>
      new sass.SassMap(OrderedMap([...rest.keywords].map(([name, value]) => [new sass.SassString(name, {quotes: false}), value]))),
    'host-args($rest...)': ([rest]) => rest,
    'host-scale($number, $by: 1.5)': ([number, by]) => {
      if (!(number instanceof sass.SassNumber && by instanceof sass.SassNumber)) throw new Error('not a number');
      return new sass.SassNumber(number.value * by.value, {numeratorUnits: number.numeratorUnits.toArray(), denominatorUnits: number.denominatorUnits.toArray()});
    },
    'host-fail($why: "no reason")': ([why]) => { throw new Error(why instanceof sass.SassString ? why.text : 'no text'); },
    'host-color($channel)': ([value]) => {
      if (value instanceof sass.SassNumber) return new sass.SassColor({red: value.value, green: 20, blue: 30, space: 'rgb'});
      if (value instanceof sass.SassColor) return value.change({alpha: 0.5});
      return new sass.SassColor({hue: 120, saturation: 50, lightness: 40, space: 'hsl'});
    },
    'host-min($a, $b)': both => {
      if (!both.every(v => v instanceof sass.SassNumber || v instanceof sass.SassCalculation)) throw new Error('not for min()');
      return sass.SassCalculation.min(both);
    },
    'host-null()': () => sass.sassNull,
    'lighten($color)': () => new sass.SassString('host', {quotes: false}),
  };
  const file = name => pathToFileURL(path.join(dir, name));
  const text = url => {
    const {protocol, href} = url;
    if (protocol === 'how:' || protocol === 'who:') return `$of: "${href.slice(4)}";\n.${href.slice(0, 3)} { of: $of }\n`;
    return protocol === 'file:' ? fs.readFileSync(fileURLToPath(url), 'utf8') : files[href];
  };
  const importers = [{
    nonCanonicalScheme: 'alias',
    canonicalize(url, context) {
      if (url.startsWith('alias:')) {
        const name = url.slice(6) + '.scss';
        return name in files ? file(name) : null;
      }
      if (url === 'how') return new URL(`how:${context.fromImport ? 'import' : 'use'}`);
      if (url === 'who') return context.containingUrl && new URL(`who:${context.containingUrl.href.split(/[/:]/).pop()}`);
      if (url === 'broken') throw new Error('This is broken.');
      const found = url.includes(':') ? url : `host:${url}`;
      return found in files ? new URL(found) : null;
    },
    load: url => ({contents: text(url), syntax: 'scss'}),
  }, {
    canonicalize: url => url.startsWith('gen:') ? new URL(url) : null,
    load(url) {
      const number = url.href.slice(4);
      if (number === '0') return null;
      return {
        contents: `$n: ${number} !default;\n.gen { n: $n; next: next() }\n@function n($x: 1) { @return $n + $x + next() }\n`,
        syntax: 'scss',
        sourceMapUrl: new URL(`http://gen/${number}`),
      };
    },
  }];
  return {functions, importers};
}

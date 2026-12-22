// Stylesheets over many lines, for source maps. A mapping that leads to the
// same line as the one before it is left out, so the others say little.
import {extendModules, extendOneFile} from './extend.mjs';
import {features} from './features.mjs';
import {nest} from './nest.mjs';
import {globals, loops, scopes} from './state.mjs';

const makers = [nest, nest, extendModules, extendModules, extendOneFile, features, scopes, globals, loops];

// A case of another area with more line breaks and other spaces.
function broken(random) {
  const {below, rarely, pick} = random;
  const files = pick(makers)(random);
  for (const name of Object.keys(files)) {
    const tokens = files[name].split(/("[^"\n]*"|'[^'\n]*'|\/\*[^]*?\*\/|\/\/.*\n|\s+|[;{},])/);
    files[name] = tokens.map(token => /^(\s+|[;{},])$/.test(token) && rarely(4)
      ? token + pick(['\n', '\n  ', '\n\n', '\t\n ', '\n', ' /* é */', '\n/* ü\n  x */\n']) : token).join('');
  }
  return files;
}

// Values that come from somewhere else, in everything that can print them.
function moved({below, rarely, pick, times}) {
  const line = () => pick(['\n', '\n', '\n  ', ' ', '\n\n']);
  // The same between statements.
  const gap = () => rarely(4) ? pick([' // ß 𝒳\n', '\n/* 𝒳\n\n   é */ ', ' /* c */']) : line();
  const globals = ['$a', '$b', '$c'], other = ['$x', '$y'];
  const used = name => `m.${name}`;
  const make = main => {
    // The names in sight, by how one reads them.
    const block = (depth, names, inRule, inMixin) =>
      `{${gap()}${times(1 + below(4), () => item(depth - 1, names, inRule, inMixin)).join('')}}${gap()}`;
    const value = names => pick([
      () => pick(names), () => pick(names), () => pick(names), () => `(${pick(names)})`, () => `${pick(names)}${line()} 1`,
      () => pick(['1px', '"é"', 'a b', `[a${line()}b]`]), () => `f(${pick(names)})`, () => `g(${pick(names)}...)`,
      () => `if(true,${line()}${pick(names)}, 2)`, () => `#{${pick(names)}}`,
    ])();
    let count = 0;
    const item = (depth, names, inRule, inMixin) => {
      const kind = below(depth > 0 ? 22 : 9), v = () => value(names);
      const local = `$l${below(3)}`, inside = [...names, local];
      const set = pick(['', '', ' !default', ' !global']);
      switch (kind) {
        case 0: case 1: case 2: case 3:
          if (inRule) return `p${count++}:${rarely(3) ? line() : ' '}${v()}${rarely(6) ? line() : ''};${gap()}`;
          return `.t${line()}{ q${rarely(3) ? line() : ''}: ${v()} }${gap()}`;
        case 4: return `${pick(names.filter(n => n[0] === '$'))}: ${v()}${set};${gap()}`;
        case 5: return `${pick(globals)}: ${v()} !global;${gap()}`;
        case 6: return inRule ? pick([`font: ${line()}{ a: ${v()};${line()}b: ${v()} }${gap()}`, `font: ${v()} {${line()}a: ${v()} }`,
          `--v: #{${v()}};${gap()}`, `@extend .t !optional;${gap()}`]) : `@import url(${rarely(2) ? 'é' : 'e'});${gap()}`;
        case 7: return pick([`/* #{${v()}} */`, '/* a\n  b\n\n c */', `/* é */${line()}`, `@foo${line()}#{${v()}} ${line()}b;`, '// c\n', '@bar;']);
        case 8: return main ? `${used(pick(other))}: ${v()};${gap()}` : '';
        case 9: case 10: case 11: {
          const selector = pick(['.t', `.t,${line()}.u`, `.é${line()}b`, '#{".s"}', `.a >${line()}.b`, '%p']);
          return `${inRule ? pick(['&:x ', '.w & ', '']) : ''}${selector} ${block(depth, names, true, inMixin)}`;
        }
        case 12: return `@media${line()}${pick(['screen', 'print', `(min-width:${line()}1px)`, `(a: #{${pick(names)}})`])}${line()}${block(depth, names, inRule, inMixin)}`;
        case 13: return `@supports${line()}(a: ${v()})${line()}${block(depth, names, inRule, inMixin)}`;
        case 14: return `@foo${line()}é ${line()}${block(depth, names, inRule, inMixin)}`;
        case 15: return `@each ${local} in ${pick([v(), `1,${line()}2`, `(a: 1,${line()}b: 2)`])} ${block(depth, inside, inRule, inMixin)}`;
        case 16: return `@for ${local} from ${pick(['1', `${line()}1`])} through 2 ${block(depth, inside, inRule, inMixin)}`;
        case 17: return `@at-root${line()}.r ${block(depth, names, true, inMixin)}`;
        case 18: return inMixin ? `@content(${v()});` : `@if ${v()} ${block(depth, names, inRule, inMixin)}`;
        case 19: return inMixin ? '' : `${inRule ? '' : '.i {'}@include n(${pick([v(), `$k: ${v()}`, `${v()},${line()}${v()}`, `${pick(names)}...`])}) using (${local}) ${
          block(depth, inside, true, inMixin)}${inRule ? '' : '}'}`;
        case 20: return `@keyframes ${line()}k {${line()}from${line()}{ a: ${v()} } 5%, ${line()}to { b: ${v()} } }`;
        default: return inMixin ? '' : `${inRule ? '' : '.i {'}@include o(${times(3 + below(2), v).join(`,${line()}`)});${inRule ? '' : '}'}`;
      }
    };
    const names = main ? [...globals, ...other.map(used), ...globals] : [...globals];
    const start = main ? `@use "m"${rarely(2) ? ` with ($x:${line()}${pick(['1', '(2 3)', '4px'])})` : ''};${gap()}`
      : other.map(name => `${name}:${line()}${pick(['5', '(6 7)', '8em'])} !default;${gap()}`).join('');
    return start + globals.map(name => `${name}: ${line()}${pick(['1', '"é"', '(1px 2px)', 'red'])};${gap()}`).join('')
      + `@function f($v) { ${rarely(4) ? '$c: $v !global; ' : ''}@return $v }${line()}@function g($v, $w: 3, $r...) { @return $v }${gap()}`
      + `@mixin n($k, $j: $k, $r...) { ${times(2, () => item(1, [...globals, '$k', '$j'], true, true)).join('')} @content($j) }${gap()}`
      + `@mixin o($k: ${line()}1, $j: $b, $r...) ${block(2, [...globals, '$k', '$j', '$r'], true, true)}${gap()}`
      + times(2 + below(3), () => item(3, names, false, false)).join('');
  };
  return {'a.scss': make(true), 'm.scss': make(false)};
}

export const maps = random => (random.rarely(3) ? broken : moved)(random);

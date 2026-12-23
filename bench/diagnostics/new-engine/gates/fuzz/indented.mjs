// The indented syntax: stylesheets of its own, and those of other fuzzers
// written in it.
export function indented(r) {
  const {below, rarely, pick, times} = r;
  const unit = pick(['  ', '  ', '  ', ' ', '    ', '\t']), out = [];
  // Few stylesheets have things in them that are often wrong.
  const wild = rarely(6), or = (usual, others) => pick(wild ? [...usual, ...others] : usual);
  const line = (depth, text, header = false) => out.push(unit.repeat(depth) + text + (rarely(5)
    ? or(header || text[0] === '@' ? [' ', ' // x', ' /* x */'] : [' ', ' // x', ' /* x */', ';', ' ;'], [';', ' /* x', '\r', ' /* x\n*/']) : ''));
  const name = () => pick(['a', 'b', 'c', 'd']);
  const br = () => rarely(3) ? '\n' + ' '.repeat(below(6)) : pick(['', '', ' ']);
  // Whether a map, a call of f() or a mixin can stand here.
  let maps = false, calls = false;
  const value = (depth = 2) => pick([
    () => or(['1', '2px', 'red', 'x', '"s"', "'q r'", '#abc', '50%', 'null', 'a b', 'a, b', '-x', '+1'], ['!important', 'u+1-2']),
    () => pick(['$v', '$w']),
    () => `#{${br()}${value(0)}${br()}}`,
    () => `x#{$v}y`,
    () => `$v ${pick(['+', '-', '==', ',', 'and', '/'])} ${value(0)}`,
    () => depth ? `(${br()}${value(depth - 1)}${br()})` : '3',
    () => depth && (wild || maps) ? `(${br()}a:${br()}${value(0)},${br()}b: ${value(0)}${rarely(3) ? ',' : ''}${br()})` : '4',
    () => depth ? `[${br()}${value(depth - 1)}${br()}]` : '5',
    () => calls || wild ? `f(${br()}${value(0)}${br()})` : 'g',
    () => `fn(${br()}1,${br()}$v${pick(['', ','])}${br()})`,
    () => `calc(1px${br()} + ${br()} 2%)`,
    () => or(['url(a.png)', 'url("a b")', 'url(a#{$v}b)', 'if(sass(true): 1; else: 2)', 'if(true, 1, 2)', 'not $v',
      'inspect($m)'], ['progid:X(a=1)', 'alpha(opacity=1)', '$m']),
  ])();
  const property = () => or(['color', 'top', 'a-#{$v}', '--x', '--y-z', 'filter', 'grid', '#{$w}'], ['*zoom']);
  const args = () => pick(['', '', '()', `(${br()}${value(0)}${br()})`, `($x: ${value(0)}${br()})`,
    `(${br()}1,${br()}2${pick(['', ','])}${br()})`]);
  const selector = () => pick([
    () => `.${name()}`, () => name(), () => `.${name()} > .${name()}`, () => `.${name()},${pick(['', ' '])}\n.${name()}`,
    () => `.${name()}, .${name()}`, () => `.x-#{$v}`, () => '#{$w}', () => '#{$w}-y:hover', () => `#i.${name()}::after`,
    () => 'a:hover', () => 'a:not(.b)', () => '%p', () => '*', () => '[a=b]', () => '[a="b c"]',
    () => or(['b'], ['> .k', '~ b']), () => `a:is(${br()}.c,${br()}.d)`,
  ])();
  const nested = () => pick([selector, selector, () => '&:hover', () => '&-x', () => '& + &', () => '.k &', () => '&.k,\n&.l'])();
  const comment = depth => {
    const pad = unit.repeat(depth);
    const more = () => pick(['more', '* star', 'x */', '', '#{$v}', '// y']);
    const rest = wild && rarely(3) ? times(below(4), () => `\n${pad}${' '.repeat(below(6))}${more()}`).join('') : '';
    const below_ = !rest && rarely(3) ? `\n${pad}${unit.repeat(1 + below(2))}${pick(['more', '* star', '#{$v}', '// y'])}` : '';
    out.push(pad + or(['// one', '//', '/* two', '/*', '/* i#{$v}', '/*! keep', '/// doc'], ['/* one */', '/* a */ ']) + rest + below_);
  };
  // A header with what stands below it.
  const block = (depth, header, inside = statements) => {
    line(depth, header, true);
    if (!wild || !rarely(9)) inside(depth + 1);
  };
  const declaration = depth => pick([
    () => line(depth, `${property()}:${pick([' ', ' ', ' ', ''])}${value()}`),
    () => line(depth, `${property()}: ${value()}`),
    () => wild ? line(depth, `color: ${pick(['a', '$v'])}${pick([',', ' +', ' and'])}\n${unit.repeat(depth + below(2))}b`) : declaration(depth),
    () => {
      line(depth, `font:${pick(['', ' x'])}`, true);
      times(1 + below(2), () => line(depth + 1, `${pick(['size', 'family'])}: ${value()}`));
    },
  ])();
  const declarations = depth => times(1 + below(2), () => declaration(depth));
  const control = (depth, inside) => pick([
    () => {
      block(depth, `@if ${value()}`, inside);
      if (rarely(2)) block(depth, `@else if ${value(0)}`, inside);
      if (rarely(2)) block(depth, '@else', inside);
    },
    () => block(depth, `@each $${pick(['v', 'e, $f', 'k'])} in ${value()}`, inside),
    () => block(depth, `@for $i from 1 ${pick(['to', 'through'])} ${pick(['3', '(1\n + 1)'])}`, inside),
    () => {
      line(depth, '$n: 2');
      block(depth, '@while $n > 0', d => { inside(d); line(d, '$n: $n - 1'); });
    },
  ])();
  let left = 14;
  const statement = depth => {
    if (rarely(9)) return out.push(pick(['', '', '   ', '\t']));
    if (rarely(8)) return comment(depth);
    if (!depth && !wild) return line(depth, `$v: ${value()}`);
    if (left-- <= 0 || depth > 4) return declaration(depth);
    pick([
      () => declaration(depth), () => declaration(depth), () => declaration(depth),
      () => block(depth, nested()), () => block(depth, nested()),
      () => { maps = true; line(depth, `$${wild ? 'v' : 'z'}: ${value()}${pick(['', '', ' !default', ' !global'])}`); maps = false; },
      () => control(depth, statements),
      () => calls && line(depth, `${pick(['+', '@include '])}${pick(['m', 'n', 'c'])}${args()}`),
      () => calls && block(depth, `${pick(['+', '@include '])}${or(['c', 'e using ($x)', 'e using (\n$x)'], ['c using ($x)', 'm'])}`),
      () => (wild || (depth && calls)) && line(depth, `@extend ${pick(['.a', '%p', '.b, .c', '.x-#{$v}'])}${or([' !optional'], [''])}`),
      () => block(depth, `@media ${pick(['screen', 'print and (a: 1)', '(min-width: 1px), screen', '(a: $v)', '#{$w}'])}`),
      () => block(depth, `@supports ${pick(['(a: b)', 'not (a: b)', '(a: b) and (c: d)', '(a:\nb)'])}`),
      () => block(depth, `@at-root${pick(['', ' .q', ' (without: media)'])}`),
      () => block(depth, `@${pick(['font-face', 'x', 'x y z', 'layer a', 'x #{$v}'])}`),
      () => line(depth, `@${pick(['debug', 'warn'])} ${value()}`),
      () => line(depth, or(['@x', '@x y', '@charset "x"'], ['@x "a', '@content'])),
    ])();
  };
  const statements = depth => times(1 + below(3), () => statement(depth));
  if (rarely(3)) out.push(pick(['@use "sass:map"', '@use "x"', '@use "x" as *', '@import x', '@import "x", y', '@forward "x"',
    '@import x.css, "y.css"', '@use "x" with ($d: 1)', '@use "x" with (\n$d: 1\n)', '@import url(z.css)']));
  out.push('$v: 1', '$w: q', `$m: (${br()}a: 1,${br()}b: 2${br()})`);
  const mixin = () => pick(['@mixin ', '=', '= ']);
  if (!rarely(12)) block(0, `${mixin()}m${pick(['($x: 1, $y: 2)', '($x: 1,\n  $y: 2\n)', '($x...)'])}`);
  if (!rarely(12)) block(0, `${mixin()}n($x: 1${br()}, $y: 2)`, declarations);
  block(0, `${mixin()}c($a...)`, d => { statement(d); line(d, pick(['@content', '@content()'])); });
  block(0, `${mixin()}e`, d => line(d, '@content(1)'));
  block(0, `@function f($a${br()})`, d => {
    if (rarely(2)) control(d, e => line(e, `@return ${value()}`));
    line(d, `@return ${pick(['$a', value()])}`);
  });
  calls = true;
  times(2 + below(3), () => pick([() => wild && statement(0), () => block(0, selector()), () => block(0, selector())])());
  let text = out.join('\n') + pick(['', '\n', '\n', '\n\n', '\n  ']);
  if (wild && rarely(2)) {
    // A small mistake.
    const at = below(text.length);
    text = text.slice(0, at) + pick(['', ' ', '\n', '  ', '\t', '{', '}', ';', '"', '(', ')']) + text.slice(at + below(3));
  }
  return {
    'a.sass': text,
    '_x.sass': `$d: 0 !default\n.x\n  y: $d${pick(['', '\n', '\n// end', '\n  /* end'])}`,
    '_y.scss': '.y { z: 1 }',
  };
}

// Writes SCSS in the indented syntax. It need not be right: Dart Sass says
// what a stylesheet means.
function toIndented(text) {
  let out = '', depth = 0, brackets = 0, start = true;
  const open = [];
  const end = () => {
    out = `${out.trimEnd()}\n${'  '.repeat(Math.max(depth, 0))}`;
    start = true;
  };
  const whole = /"(?:\\[^]|[^"\\])*"|'(?:\\[^]|[^'\\])*'|\/\*[^]*?\*\/|\/\/.*|url\([^)]*\)|\\[^]/y;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    whole.lastIndex = i;
    const token = whole.exec(text)?.[0];
    if (token) {
      out += token;
      i += token.length - 1;
      if (token.startsWith('//') || (token.startsWith('/*') && start)) end(); else start = false;
    } else if (text.startsWith('#{', i)) {
      open.push('#');
      out += '#{';
      i++;
      brackets++;
      start = false;
    } else if (c === '{' && !brackets) {
      open.push('{');
      depth++;
      end();
    } else if (c === '}') {
      if (open.pop() === '#') { out += c; brackets--; } else { depth--; end(); }
    } else if (c === ';' && !brackets) {
      end();
    } else if (/\s/.test(c)) {
      if (!start) out += /[\r\n]/.test(c) && !brackets ? ' ' : c;
    } else {
      if ('(['.includes(c)) brackets++;
      if (')]'.includes(c) && brackets) brackets--;
      out += c;
      start = false;
    }
  }
  return out.trimEnd() + '\n';
}

export const alsoIndented = areas => r => {
  const result = {};
  for (const [name, text] of Object.entries(r.pick(areas)(r))) {
    const change = name.endsWith('.scss') && !name.includes(':') && (name === 'a.scss' || !r.rarely(3));
    result[change ? name.replace(/scss$/, 'sass') : name] = change ? toIndented(text) : text;
  }
  return result;
};

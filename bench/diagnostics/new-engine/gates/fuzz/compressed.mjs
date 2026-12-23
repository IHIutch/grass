// Stylesheets that are printed as compressed CSS.
import {callables} from './callables.mjs';
import {extendOneFile, extendPlaces} from './extend.mjs';
import {escapes, features} from './features.mjs';
import {imports, importsCss} from './imports.mjs';
import {maps} from './maps.mjs';
import {nest} from './nest.mjs';
import {colors, numbers} from './values.mjs';

const others = [nest, nest, maps, maps, features, escapes, extendOneFile, extendPlaces, imports, importsCss, callables, colors, numbers];

function own({below, rarely, pick, times}) {
  const digits = n => times(1 + below(n), () => below(10)).join('');
  const number = () => (rarely(3) ? '-' : '') + pick([
    () => String(below(300)), () => `0.${digits(4)}`, () => `.${digits(12)}`, () => `${below(20)}.${digits(11)}`,
    () => `0.${'0'.repeat(below(10))}${digits(4)}`, () => `1e-${below(14)}`, () => `${below(3)}.0`, () => `${digits(9)}e12`,
  ])() + pick(['', '', 'px', '%', 'em', 'deg']);
  const hex = n => times(n, () => below(16).toString(16)).join('');
  const color = () => pick([
    () => pick(['red', 'black', 'white', 'fuchsia', 'magenta', 'aqua', 'TAN', 'transparent', 'rebeccapurple', 'darkslategrey', 'azure']),
    () => `#${hex(3)}`, () => `#${hex(6)}`, () => `#${hex(8)}`, () => `#${hex(1).repeat(2)}${hex(1).repeat(2)}${hex(1).repeat(2)}`,
    () => `rgba(#${hex(6)}, ${pick(['0', '.5', '0.123', '1', '.12345678901'])})`,
    () => `rgb(${below(256)}, ${below(256)}, ${below(256)})`,
    () => `hsl(${below(720) - 180}, ${below(101)}%, ${below(101)}%)`,
    () => `hsla(${below(40) * 10}, ${below(11) * 10}%, ${below(11) * 10}%, .${below(10)})`,
    () => `hsl(${below(360)}, 50%, ${pick(['-10', '120', '100.5'])}%)`,
    () => `mix(#${hex(3)}, #${hex(6)}, ${below(101)}%)`, () => `rgba(${color()}, .${below(10)})`,
    () => `${pick(['lighten', 'darken', 'saturate'])}(#${hex(6)}, ${below(40)}%)`,
  ])();
  const text = () => pick(['"a b"', '"a, b"', "'é'", '"\\e001"', '"\\e001 1"', '\\e002 x', 'é', 'a\\ b', '"\\a b"', '"it\'s"',
    '#{"\\e003 z"}', '"  x  "', '#{"0.50, 0.5"}', '#{0.5}', '"#{0.5}"', '"\t"', '\u{10ffff}', '"\\10fffd"']);
  const calc = () => pick([
    () => `calc(${number()} + 0.5vw)`, () => `calc(0.5px * var(--x))`, () => `calc(1px + 2vw * var(--y) / 3)`,
    () => `calc((1px + 0.25vw) * var(--x) - (2em - var(--y)))`, () => `min(0.5px, 1vw, var(--z))`, () => `clamp(0.5px, 10vw, 0.75em)`,
    () => `max(1px + 1vw, 0.5em / var(--w))`, () => `calc(-0.5px - 1vw)`, () => `calc(infinity * 1px)`,
    () => `calc(1px - (0.5em + 1vw))`, () => `calc(var(--a) / (var(--b) / 0.5))`,
  ])();
  // Not here is what the engine refuses in any style, such as `hwb()`.
  const plain = () => pick([
    () => `foo(${value(1)}, 0.5)`, () => 'url(a.png)', () => 'url("a, b")', () => `rgba(var(--a), 0.5)`,
    () => `cubic-bezier(0.25, 0.10, 0.25, 1)`, () => `linear-gradient(to left, ${color()}, ${color()} 0.5%)`, () => 'progid:X.Y(a=0.5, b=1)',
  ])();
  const value = depth => pick([
    number, number, color, color, text, calc, plain, () => pick(['null', 'true', 'a-b', 'auto', '!important', '1 !important']),
    ...depth > 0 ? [
      () => times(2 + below(2), () => value(depth - 1)).join(pick([', ', ', ', ' ', ',', ' / '])),
      () => `(${times(2, () => value(depth - 1)).join(pick([', ', ' ']))})`,
      () => `[${times(1 + below(3), () => value(depth - 1)).join(pick([', ', ' ']))}]`,
      () => `list.${pick([`slash(${value(0)}, ${value(0)})`, `append((${value(0)}, 1), ${value(0)})`, `append((), ${value(0)}, comma)`])}`,
      () => `f(${value(depth - 1).replace(' !important', '')})`, () => `"" + (${value(0)})`, () => `#{${value(0)}}`,
      () => `meta.inspect((${value(0)}))`, () => `join((0.5, 1), (0.25 2), $separator: ${pick(['comma', 'space', 'slash'])})`,
    ] : [],
  ])();
  const compound = () => pick(['.a', '.b', 'div', '*', '#i', '%p', '%q', '.a.b', 'a:hover', 'p::before', ':not(.a, .b > .c)',
    ':is(.a , .b)', ':not(%p)', '.a:not(%p)', '.c:not(%p, .d)', ':where( .x  + .y , z)', ':nth-child(2n + 1)', ':lang(en, de)',
    '[a]', '[a=b]', '[a="b"]', '[a="b c"]', "[a = 'b' i]", '[a=b i]', '[a~="1" s]', '[a^="é"]', '[a="\ue001"]', '[a="\ue001 b" i]',
    '.é', '::slotted(.a , .b)', ':host(.a)', ':has(> .a, + .b)', ':matches(.a,.b)', ':FOO(a , b)', '::cue( a, b )']);
  const complex = () => times(1 + below(3), compound)
    .reduce((a, b) => a + pick([' ', ' > ', '>', ' + ', ' ~ ']) + b);
  const selector = () => times(1 + rarely(2) + rarely(4), complex).join(pick([', ', ',\n']));
  const feature = () => pick(['(min-width: 100px)', '(width >= 0.5px)', '(color)', '(1px < width <= 2px)', '(a:b)', '(max-width: #{0.5}px)',
    `(min-width: ${number()})`]);
  const query = () => pick([
    () => pick(['screen', 'print', 'not print', 'only screen', 'ALL']), feature, feature, () => `${feature()} and ${feature()}`,
    () => `screen and ${feature()}`, () => `${feature()} or ${feature()}`, () => `not all and ${feature()} and ${feature()}`,
  ])();
  const supports = () => pick(['(a: b)', '(a: 0.5)', 'not (a: b)', '(a: b) and (c: d)', 'not ((a: b) or (c: d))', 'selector(.a > .b)',
    '(--x: y)', '((a: b))', `(a: ${pick(['1 2', '0.5, 1', '#{0.5}'])})`, '#{"(a: b)"}', 'foo( a , b )', '(foo bar)']);
  const comment = () => pick(['/* gone */', '/*! kept */', '/*! a\n   * b\n   */', '/*!*/', '/* é */', '/*! é #{0.5} */', '/*#{"!"} made */', '// x\n']);
  const statement = depth => pick([
    ...times(6, () => () => `p${below(9)}: ${value(2)};`), comment,
    () => pick([`--v: ${pick(['{a: b}', ' 0.50  x', 'a, b', '#{0.5}', 'a\n     b', '{\n  a: b;\n\n  c: d\n}', '"é"'])};`,
      `#{--w}: ${value(1)};`, `font: { a: ${value(0)}; b: ${value(0)} }`, 'font: 0.5px { family: a, b }']),
    () => rarely(3) ? `@extend ${pick(['.a', '%p', '.b', '%q'])} !optional;` : '@foo a, 0.5;',
    ...depth > 0 ? [() => rule(depth - 1), () => rule(depth - 1), () => wrapped(depth - 1, inside => `{ ${inside} }`, statement)] : [],
  ])();
  const lines = (depth, make) => times(below(5), () => make(depth)).join(pick(['\n', ' ', '\n\n']));
  const rule = depth => `${selector()} { ${lines(depth, statement)} }`;
  const wrapped = (depth, block, make) => pick([
    () => `@media ${times(1 + rarely(3), query).join(', ')} ${block(lines(depth, make))}`,
    () => `@supports ${supports()} ${block(lines(depth, make))}`,
    () => `@${pick(['layer', 'container', 'foo'])} ${pick(['a', 'a, b', '(min-width: 0.5px)', 'x  >  y', ''])} ${block(lines(depth, make))}`,
  ])();
  const top = depth => pick([
    ...times(4, () => () => rule(2)), comment,
    () => `@import ${pick(['url(a.css)', 'url("a.css")', '"a.css"', "'a.css'", 'url(a.css) screen', '"a.css" screen and (min-width: 1px), print',
      '"http://x/y"', '"a.css" supports(a: b)', '"a.css" layer(x) supports(not (a: b)) print', 'url("a b.css") print', '"//x/y", "z.css" all',
      'url(#{"x"}.css)', 'url(é.css)', "url('it.css') (a: b)", 'URL(a.css)'])};`,
    () => `@keyframes ${pick(['k', '"k"', 'a-b'])} { ${times(1 + below(3), () => `${pick(['from', 'to', '0%', '0%, 50%', 'from,to', '12.50%'])} { a: ${value(1)} }`).join(' ')} }`,
    () => `@font-face { font-family: ${text()}; src: url(a) format("b"), url(c); }`,
    () => pick(['@charset "utf-8";', '@foo;', '@foo   bar  baz;', '@foo "a", b;', '@page :first { margin: 0.5cm }', '@namespace a url(b);']),
    ...depth > 0 ? [() => wrapped(depth - 1, inside => `{ ${inside} }`, top)] : [],
  ])();
  const head = '@use "sass:list";\n@use "sass:meta";\n@function f($x) { @return $x; }\n';
  const start = rarely(4) ? '%p { x: y }\n' : '';
  return {'a.scss': head + start + times(1 + below(3), () => top(2)).join('\n') + '\n'};
}

export const compressed = random => ({...(random.rarely(2) ? random.pick(others) : own)(random), 'style:compressed': ''});

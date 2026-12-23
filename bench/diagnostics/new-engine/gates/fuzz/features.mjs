// What was added after the first version: plain CSS imports, @at-root queries,
// slash lists and the $module argument, over three modules.
const defined = {
  own: '@mixin w { @at-root (without: media) { @content } }\n',
  module: `$v: 1; @function f($x) { @return $x + 1 }
@mixin m { @at-root .m { p: 1 } } @mixin i { @import 'i.css'; }\n`,
};

export function features({below, rarely, pick, times}) {
  const comments = rarely(3);
  const url = () => pick(["'x.css'", '"http://e.org/a"', "'//e.org/b'", 'url(z.css)', "url('q')", 'url(#{$g}.css)']);
  const conditions = ['', '', '', ' print', ' screen and (a: $g)', ' supports(a: b)', ' supports(not (a: b)) print',
    ' layer(m)', ' layer', ' #{$g}'];
  const imports = () => `@import ${rarely(4) ? `${url()}, ` : ''}${url()}${pick(conditions)};`;
  const atRule = () => pick(['@media print', '@media (a: b)', '@supports (c: d)', '@foo z', '@layer l',
    '@media screen and (x: 1px)']);
  const query = () => pick(['', '', '(without: media)', '(without: rule)', '(without: all)', '(with: media)',
    '(with: rule)', '(without: supports media)', '(with: all)', '(without: foo)', '(with: supports rule)',
    '(without: layer)']);
  // The statements of one file. Only the entry can use the other two modules.
  const file = entry => {
    const other = () => pick(entry ? ["'b'", "'c'", 'null', "'list'"] : ['null', "'list'"]);
    const value = () => pick(['1', '$g', 'list.slash(1, $g)', 'list.slash(1 2, 3)',
      'list.separator(list.slash(1, 2))', `function-exists('f', ${other()})`,
      `global-variable-exists('v', ${other()})`, `mixin-exists('m', ${other()})`,
      `call(get-function('f', $module: ${entry ? pick(["'b'", "'b'", "'c'"]) : 'null'}), 2)`,
      "function-exists('slash', 'list')", entry ? `ask(${other()})` : '7', entry ? 'b.f(3)' : 'f(3)']);
    const declaration = () => `${pick(['p', 'q', 'r'])}: ${value()};`;
    const comment = () => comments && rarely(4) ? `/* ${below(9)} */\n` : '';
    const block = (depth, inRule) => times(below(3) + (depth < 2 ? 2 : 1),
      () => `${comment()}${statement(depth + 1, inRule)}\n`).join('');
    const include = inRule => pick([entry ? '@include b.m;' : '', entry ? '@include b.i;' : '',
      inRule ? `@include w { ${declaration()} }` : `@include w { .w { ${declaration()} } }`]);
    const statement = (depth, inRule) => {
      const kind = below(16);
      if ((inRule && kind < 5) || depth > 4) return inRule ? declaration() : `.z { ${declaration()} }`;
      if (kind < 8) {
        const nested = ['&:hover', '& .f', '.i &'];
        return `${pick(['.a', '.b', '.c > d', 'e', '.g, .h', ...(inRule ? nested : [])])} {\n${block(depth, true)}}`;
      }
      if (kind < 10) return `${atRule()} {\n${block(depth, inRule)}}`;
      if (kind < 13) {
        const which = query();
        const selector = which ? '' : inRule ? pick(['.y', '.y &', '']) : '.y';
        // Whether declarations still have a rule to be in.
        const keeps = which ? inRule && /rule|all/.test(which) === which.startsWith('(with:') : selector !== '';
        return `@at-root ${which || selector} {\n${block(depth, keeps)}}`;
      }
      if (kind === 13) return imports();
      if (kind === 14) return include(inRule);
      return inRule ? declaration() : `$g: ${pick(['1', 'print', '2px'])};`;
    };
    return times(2 + below(3), () => `${comment()}${statement(0, false)}\n`).join('');
  };
  const ask = `@function ask($m) { @return function-exists('f', $m) global-variable-exists('g', $m) }\n`;
  const own = "@use 'sass:list'; $g: 1;\n";
  return {
    'a.scss': `@use 'sass:list'; @use 'b'; @use 'c'; $g: 1;\n${ask}${defined.own}${file(true)}`,
    'b.scss': (rarely(3) ? "@forward 'c' hide $g, f, m, i, w;\n" : '') + own + defined.own + defined.module + file(false),
    'c.scss': `${own}$v: 3; @function f($y) { @return $y * 2 }\n${defined.own}${file(false)}`,
  };
}

// The syntax of imports, media queries, supports conditions and @at-root
// queries, with whitespace and comments anywhere.
export function syntax({below, rarely, pick, times}) {
  const maybe = () => pick(['', '', ' ', '  ', '\n ']), space = () => pick([' ', ' ', '  ', '\n  ']);
  const value = () => pick(['b', '1px', '1 + 1', '$w', '#{$m}', '"q"', 'a, b', 'f(1)', '1px + $w']);
  const feature = () => `(${maybe()}${pick(['a', 'min-width', '#{$m}'])}${maybe()}:${maybe()}${value()}${maybe()})`;
  const supports = depth => {
    const kind = below(depth > 2 ? 3 : 8), inner = () => `(${supports(depth + 1)})`;
    if (kind < 3) return feature();
    if (kind === 3) return `not${space()}${inner()}`;
    if (kind === 4) return `${inner()}${space()}${pick(['and', 'or', 'AND'])}${space()}${inner()}`;
    if (kind === 5) return `selector(a${space()}${pick(['>', ''])}${space()}b)`;
    return kind === 6 ? '#{"(a: b)"}' : inner();
  };
  const media = () => {
    const one = () => pick(['print', 'NOT print', 'only screen', '#{$m}', feature(), '(width >= 1px)',
      '(1px < width <= $w)', 'not (a: b)', '(a: b) or (c: d)'])
      + (rarely(3) ? `${space()}${pick(['and', 'AND'])}${space()}${feature()}` : '');
    return one() + (rarely(4) ? `${maybe()},${maybe()}${one()}` : '');
  };
  const url = () => pick(["'x.css'", '"y.css"', "'//a/b'", "'http://a?b=c&d'", 'url(x)', 'url( x.css )', "url('x')",
    'url("a#{$m}b")', 'url(a#{$m}b)', 'URL(x)', "'x#{$m}.css'", 'url(a+b)']);
  const condition = () => pick([supports(0), `a:${maybe()}${value()}`, 'not (a: b)']);
  const modifiers = () => pick(['', '', space() + media(), `${space()}supports(${maybe()}${condition()}${maybe()})`,
    `${space()}layer`, `${space()}layer(${maybe()}a.b${maybe()})`, `${space()}foo(1  2)`])
    + (rarely(3) ? space() + media() : '');
  const comment = () => rarely(3) ? pick(['/* 1 */', ' /* 2 */ ', '\n/* 3 */\n', ' // 6\n']) : '';
  const query = () => `${pick(['with', 'without', 'WITHOUT', '#{"without"}'])}${maybe()}:${maybe()}`
    + pick(['media', 'rule', 'all', 'supports', 'MEDIA', '"media"', '#{$q}', 'media rule', 'foo', 'layer']);
  const body = depth => times(1 + below(3), () => comment() + statement(depth + 1)).join('') + comment();
  const statement = depth => {
    const kind = below(depth > 3 ? 2 : 11);
    if (kind < 3) return pick(['p: 1;', 'q: 2;\n', 'r: a;']);
    if (kind < 5) return `${pick(['a', '.b', '& c'])} {${body(depth)}}${pick(['', '\n', '\n\n'])}`;
    if (kind === 5) return `@import ${url()}${modifiers()};`;
    if (kind < 9) return `@at-root ${pick(['', '.z ', `(${maybe()}${query()}${maybe()}) `])}{${body(depth)}}\n`;
    return `${pick([`@media ${media()}`, `@supports ${supports(0)}`, '@foo x', '@layer a'])} {${body(depth)}}`;
  };
  const imports = () => `@import ${url()}${modifiers()};`;
  const c = comment;
  return {
    'a.scss': '$w: 5px; $m: print; $q: media;\n' + pick([
      () => `${c()}${imports()}${c()}a { b: c }${c()}${rarely(2) ? imports() : ''}${c()}`,
      () => `@supports ${supports(0)} {${c()}a { b: c }${c()}}`,
      () => `${c()}${pick(['a', '@media print'])} {${c()}.k {${body(1)}}${c()}}${c()}.l {${body(1)}}${c()}`,
    ])(),
  };
}

// Names with escapes, wherever a name can be.
export function escapes({below, rarely, pick, times}) {
  const part = () => pick(['a', 'b', '-', '_', '1', 'é', '\\:', '\\/', '\\.', '\\+', '\\-', '\\g', '\\_', '\\é', '\\31 ', '\\{', '\\@']);
  const kept = () => pick(['a', 'b', '-c', '_d', '\\:', '\\/', '\\.', '\\+', '\\(', '\\,', '\\&', '\\#', '\\!']);
  const name = () => pick(['a', 'b', 'é', '-x', '\\:']) + times(below(3), rarely(4) ? part : kept).join('');
  const names = times(3, name), one = () => pick(names);
  const simple = () => pick([one, () => `.${one()}`, () => `#${one()}`, () => `.x:${one()}`, () => `.x:not(.${one()})`,
    () => `x[${one()}]`, () => `x[y=${one()}]`, () => `%${one()}`, () => `.x::${one()}`])();
  const value = () => pick([one, () => `#${one()}`, () => `#{'${one()}'}`, () => `##{${one()}}`, () => `"${one()}"`, () => `str-length(${one()})`,
    () => `1${one()}`, () => `1x${one()} + 2`, () => `url(${one()})`, () => `f(${one()})`, () => `"a" + ${one()}`])();
  const block = depth => `{${times(1 + below(2), () => {
    const kind = below(depth > 1 ? 4 : 7);
    if (kind < 2) return `p: ${value()};`;
    if (kind === 2) return `--${one()}: ${pick(['', 'x '])}${one()}${pick(['', '#{1}'])}${one()};`;
    if (kind === 3) return `@foo ${one()} ${one()};`;
    if (kind === 4) return `&${pick(['', '-', '.'])}${one()} ${block(depth + 1)}`;
    return kind === 5 ? `@extend ${pick(['.', '%'])}${one()} !optional;` : `${simple()} ${block(depth + 1)}`;
  }).join(' ')}}`;
  const media = () => `@media ${one()} and (${one()}: ${one()}) { a { b: c } }\n`;
  return {'a.scss': times(1 + below(3), () => rarely(5) ? media() : `${simple()}${rarely(3) ? ` ${simple()}` : ''} ${block(0)}\n`).join('')};
}

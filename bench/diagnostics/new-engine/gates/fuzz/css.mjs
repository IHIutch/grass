// CSS that Sass mostly passes on: text it doesn't look into, calculations,
// and selectors with too many combinators or too few.

export function raw({below, rarely, pick, times}) {
  const space = () => pick(['', '', ' ', '  ', '\t', '\n', '\n  ', '\n\n    ', ' \n \n', '\r\n ', ' /* c */ ']);
  const strings = ['"q"', "'q r'", '"\\"#{$g}"', '"a\\\n b"'];
  const urls = ['url(a//b)', 'url( x )', 'url(a#{$g}b)', 'url(a b)', 'url("x")', 'url-prefix(a//b)', 'URL(a)',
    'url(a\\)b)', 'urls(a)', '-url(a)', 'xurl(a)', 'u', 'url'];
  const plain = ['a', '1px', '#{$g}', '#{$g}-b', '#{$g}#{1 + 1}x', '#{$g}url(a)', ',', '!important', '$g', '&', '+', '/', '%', '@x',
    '\\31 23', 'a\\/b', '--x', '-', ':', '5\\9', '#fff', '*'];
  const token = depth => {
    if (depth < 3 && rarely(5)) {
      const [open, close] = pick(['()', '[]', '{}']);
      return open + space() + tokens(depth + 1, rarely(3) ? ';' : '') + space() + close;
    }
    return rarely(4) ? pick(strings) : rarely(4) ? pick(urls) : pick(plain);
  };
  const tokens = (depth, last = '') => times(1 + below(4), () => token(depth) + space()).join('') + last;
  // Without braces, which would begin a block.
  const flat = () => times(1 + below(4), () => {
    const token = pick([...plain.filter(p => p !== '$g' && p !== '&'), ...strings, ...urls, '(a;b)', '[a  b]', '(\n a)', '( // x\n b)']);
    return token + space() + (rarely(6) ? '// y\n' : '');
  }).join('');
  const custom = indent => `${indent}--${pick(['a', 'b', 'c#{$g}', '#{$g}'])}:${space()}${tokens(0)}${pick(['', '', '// z\n'])};`;
  const document = () => {
    const one = () => pick(['url(http://a.b/)', 'url("x")', 'url-prefix()', 'url-prefix("")', "url-prefix('')", 'url-prefix(a#{$g})',
      'domain(m.org)', 'domain( "m.org")', 'regexp("a.*")', '#{$g}', '#{"url(x)"}', 'url( y )', 'url-prefix(#{""})']);
    return `@${pick(['-moz-document', '-moz-document', 'document', '-o-document'])} ${one()}${rarely(3) ? `,${space()}${one()}` : ''}`;
  };
  const statement = depth => {
    const kind = below(depth > 2 ? 4 : 10);
    if (kind < 3) return custom(pick(['', '  ', '    ', '\n\t', '\n      ']));
    if (kind === 3) return pick(['--e:;', '--#{f}:;', '#{"--g"}: null;', '#{"--g"}: "";', '#{"--h"}: ();', 'p: #{""};', '#{--i}: 1  2;',
      'filter: progid:A.B(a=1,  b="2");', 'p: url(a\\)b);', 'p: element(#a  b);', 'p: expression(a  b)']);
    if (kind === 4) return `@foo ${flat()};`;
    if (kind === 5) return `@${pick(['foo', 'font-face', '-x-y'])} ${flat()}{${block(depth)}}`;
    if (kind === 6) return `${document()} {${block(depth)}}`;
    if (kind === 7) return `@supports ${pick(['', 'not '])}(--a:${tokens(0, '').replace(/[{};]/g, '')}) {${block(depth)}}`;
    return `${pick(['.a', '& .b', '&:hover'])} {${block(depth)}}`;
  };
  const block = depth => times(1 + below(3), () => statement(depth + 1)).join(pick([' ', '\n']));
  return {'a.scss': `$g: ${pick(['g', '"h i"', '1px'])};\n.r {${block(0)}}\n${rarely(2) ? `${document()} { .q {${block(1)}} }` : ''}`};
}

export function calculations({below, rarely, pick, times}) {
  const number = () => pick(['0', '1', '2', '-3', '.5', '7.25', '10', '-0.5', '100']);
  const unit = () => pick(['', '', '', 'px', 'px', 'in', '%', 'deg', 'rad', 'em', 's']);
  const same = pick(['', '', 'px', 'deg']);
  const atom = () => rarely(3) ? number() + unit() : number() + same;
  const text = () => pick(['var(--x)', 'env(y)', 'infinity', '-infinity', 'pi', 'e', 'NaN', '#{1 + 1}', '$n', '$v', 'foo', '"q"']);
  const one = ['sqrt', 'sin', 'cos', 'tan', 'asin', 'acos', 'atan', 'abs', 'exp', 'sign', 'calc', 'round'];
  const two = ['pow', 'log', 'atan2', 'mod', 'rem', 'round', 'hypot', 'min', 'max', 'calc-size'];
  const expression = depth => {
    const kind = below(depth > 2 ? 5 : 12), inner = () => expression(depth + 1);
    if (kind < 4) return atom();
    if (kind === 4) return text();
    if (kind < 7) return `${pick(one)}(${inner()})`;
    if (kind < 9) return `${pick(two)}(${inner()}${rarely(8) ? '' : `, ${inner()}`})`;
    if (kind === 9) return `${pick(['clamp', 'hypot', 'min'])}(${inner()}, ${inner()}, ${inner()})`;
    if (kind === 10) return `round(${pick(['up', 'down', 'nearest', 'to-zero', 'var(--s)', 'x'])}, ${inner()}${rarely(6) ? '' : `, ${inner()}`})`;
    return `${pick(['calc', ''])}(${inner()} ${pick(['+', '-', '*', '/'])} ${inner()})`;
  };
  const channel = () => pick(['1', '20', '30%', 'var(--x)', '1/2', '3/var(--a)', '$n', 'b', '4/50%', '5/6/7', 'calc(1 + 2)']);
  const last = () => rarely(3) ? ` / ${pick(['.5', '50%', 'var(--a)', '$n', 'b / c'])}` : '';
  const color = () => `${pick(['rgb', 'rgba', 'hsl', 'rgb'])}(${rarely(3) ? pick(['from red', 'from var(--c)', 'FROM $v']) + ' ' : ''}${
    [channel(), channel(), channel()].slice(0, rarely(9) ? 2 : 3).join(' ')}${last()})`;
  // Functions of the stylesheet may have such names, and a slash next to a
  // call of one divides.
  const own = rarely(3) ? times(1 + below(2), () =>
    `@function ${pick(['sin', 'pow', 'mod', 'round', 'hypot', 'max', 'log'])}($a: 1, $b...) { @return ${pick(['$a', '3', '2px', 'x', '$a / 2'])} }\n`).join('') : '';
  const part = () => pick(['1', '$n', '6px', 'sin(2)', 'pow(3, 2)', 'mod(7, 4)', 'max(1, 2)', 'log(4)', 'round(2.5)', 'hypot(3, 4)', 'calc(1 + 1)']);
  if (own && rarely(2)) return {'a.scss': `$n: ${number()};\n${own}a { p: ${part()}/${part()}${pick(['', '', ' x', ' + 1', `/${part()}`])}; }\n`};
  // One at a time, because most mistakes end the compile.
  return {'a.scss': `$n: ${number()}; $v: var(--v);\n${own}a { p: ${rarely(4) ? color() : expression(0)}; q: ${
    pick(['$n * 2', 'sin($n)', 'pow(2, 3px / 1px)', 'mod(7px, 4px)', 'calc(1px + 2%)'])} }\n`};
}

export function combinators({below, rarely, pick, times}) {
  const shared = pick([['a', '.b', '.c'], ['.b', '.c', '.d', '%p'], ['.b', '.b.c', '.d:hover']]);
  const simple = () => pick(shared);
  const combinator = () => pick([' ', ' ', ' > ', '>', ' + ', ' ~ ', ' > > ', ' > + ', ' ~ > ~ ']);
  const complex = () => (rarely(5) ? pick(['> ', '+ ', '> > ']) : '') + simple()
    + times(below(3), () => combinator() + simple()).join('') + (rarely(5) ? pick([' >', ' +', ' > ~']) : '');
  const nested = () => pick([complex, complex, () => `&${combinator()}${simple()}`, () => `${simple()}${combinator()}&`,
    () => `&${pick(['.x', ':hover', ' >', ' > >'])}`, () => `:${pick(['is', 'not', 'has', 'where'])}(${complex()})`,
    () => `> ${simple()}`, () => simple() + ' >', () => '>'])();
  const list = make => make() + (rarely(4) ? `, ${make()}` : '');
  // Mostly without @extend, and never across media queries.
  const extend = rarely(2), media = !extend;
  const block = depth => times(1 + below(3), () => {
    const kind = below(depth > 3 ? 4 : 10);
    if (kind < 3 || (kind === 3 && !extend)) return `p: ${below(9)};`;
    if (kind === 3) return `@extend ${pick(shared.filter(s => !/.[.:]/.test(s)))} !optional;`;
    if (kind === 4 && media) return `@media ${pick(['print', '(a: b)'])} { ${block(depth + 1)} }`;
    if (kind === 5) return `@at-root ${list(complex)} { ${block(depth + 1)} }`;
    if (kind === 6) return `@include m { ${block(depth + 1)} }`;
    return `${list(nested)} { ${block(depth + 1)} }`;
  }).join(' ');
  return {'a.scss': `@mixin m { ${list(nested)} { @content } }\n`
    + times(2 + below(3), () => `${list(complex)} { ${block(0)} }\n`).join('')};
}

// What Dart Sass warns about: all deprecated syntax and functions the engine
// knows, `@warn` and `@debug`, over three files with functions and mixins, so
// that each message has a trace. The expressions are varied, because some
// messages write them again.
export function warnings({below, rarely, pick, times}) {
  const unit = () => pick(['', '', 'px', '%', 'em', 'deg', 's']);
  const number = () => pick(['0', '1', '2', '3.50', '.5', '10', '100', '1e2', '-4', '+7']) + unit();
  const color = () => pick(['red', '#abc', '#AABBCC', 'rgb(1, 2, 3)', 'hsl(120deg, 40%, 50%)', 'rgba(red, .5)',
    '#12345678', 'blue']);
  const text = () => pick(['"a"', "'b'", '"it\'s"', "'say \"x\"'", '"a#{$n}b"', 'word', 'x#{1 + 1}-y', '"\\\\"', "'\\'q'"]);
  const simple = () => pick([number, number, number, () => '$n', () => '$n', () => '$px', text, color, () => 'null',
    () => 'true', () => '$list', () => '$map', () => '&'])();
  // Without a unit, so that any two of them go together.
  const pure = depth => {
    const kind = depth > 3 ? below(4) : below(12);
    if (kind < 3) return pick(['1', '2', '3.50', '.5', '10', '1e2', '-4', '+7']);
    if (kind < 5) return pick(['$n', '$n', '$_x-y', 'one()']);
    if (kind < 7) return `(${pure(depth + 1)})`;
    if (kind < 9) return `${pure(depth + 1)}${pick(['/', ' / ', ' /', '/ '])}${pure(depth + 1)}`;
    return `${pure(depth + 1)}${pick([' + ', ' - ', ' * ', '+', '*', ' % ', ' +'])}${pure(depth + 1)}`;
  };
  const numeric = depth => {
    const kind = depth > 3 ? below(4) : below(16);
    if (kind < 3) return number();
    if (kind < 5) return pick(['$n', '$px', '$_x-y', 'one()']);
    if (kind < 8) return `${numeric(depth + 1)}${pick(['/', ' / ', ' /', '/ '])}${numeric(depth + 1)}`;
    if (kind < 10) return pick([`(${pure(depth + 1)})`, pure(depth + 1), `${number()} * ${pure(depth + 1)}`]);
    if (kind < 12) return `(${numeric(depth + 1)})`;
    if (kind === 12) return `one(${numeric(depth + 1)})`;
    if (kind === 13) return `math.max(${pure(depth + 1)}, 1)`;
    if (kind === 14) return `${pick(['-', '+'])}${pick(['$n', '(2)', 'one()'])}`;
    return `nth(${numeric(depth + 1)} 2, 1)`;
  };
  const any = depth => {
    const kind = depth > 2 ? 0 : below(20);
    if (kind < 5) return simple();
    if (kind < 8) return numeric(depth + 1);
    if (kind === 8) return `${any(depth + 1)}${pick([' == ', ' != ', '==', ' and ', ' or '])}${any(depth + 1)}`;
    if (kind === 9) return `${pure(depth + 1)}${pick([' < ', ' >= ', '>', ' + ', ' - '])}${pure(depth + 1)}`;
    if (kind === 10) return `(${any(depth + 1)})`;
    if (kind === 11) return `(${any(depth + 1)}, ${any(depth + 1)}${rarely(3) ? ',' : ''})`;
    if (kind === 12) return `[${any(depth + 1)}${pick([' ', ', '])}${any(depth + 1)}]`;
    if (kind === 13) return `(${pick(['a', '1', '"k"', '$n'])}: ${any(depth + 1)})`;
    if (kind === 14) return `if(${condition(depth + 1)}, ${any(depth + 1)}, ${any(depth + 1)})`;
    if (kind === 15) return `f(${any(depth + 1)}${rarely(2) ? `, $y: ${any(depth + 1)}` : ''})`;
    if (kind === 16) return `${pick(['not ', '-', '+', 'not '])}${pick(['$n', '$px', '(1)', 'word', '"a"'])}`;
    if (kind === 17) {
      return `${pick(['$n', '1', '$list', 'word'])} ${pick(['-', '+'])}${pick(['2', '$n', '(1)', 'one()'])}`;
    }
    if (kind === 18) {
      return pick(['()', '(1,)', '($n,)', 'url(a.png)', 'url("b")', 'fn(1, $n...)', 'g#{$n}h(1)', 'var(--x)',
        'calc(1px + $px)', 'math.$pi', '#{$n}', '#{$n + 1}', '!important', 'a b', 'meta.inspect(1 2)']);
    }
    return call(depth + 1);
  };
  const condition = depth => pick([() => any(depth), () => pick(['true', 'false', '$n', 'not $n', '$n == 1', '&',
    '$n and $px', 'not ($n or $px)', 'null'])])();
  // Deprecated functions, or deprecated ways to call them.
  const call = depth => {
    const amount = () => pick(['10%', '10%', '5', '0%', '100%', '$n', '30.5%', '0.5', '20px']);
    const shade = () => pick([color(), color(), '$c']);
    const one = pick(['red', 'green', 'blue', 'hue', 'saturation', 'lightness', 'alpha', 'opacity', 'grayscale',
      'complement', 'invert', 'whiteness', 'blackness', 'ie-hex-str']);
    const ofColor = pick(['red', 'green', 'blue', 'hue', 'saturation', 'lightness', 'alpha', 'opacity', 'whiteness',
      'blackness']);
    const change = pick(['adjust-color', 'color.adjust', 'change-color', 'color.scale', 'color.change']);
    const channel = pick(['lightness', 'saturation', 'alpha', 'red', 'hue']);
    const fade = pick(['lighten', 'darken', 'saturate', 'desaturate', 'opacify', 'fade-in', 'transparentize', 'fade-out']);
    const ofNumber = pick(['abs', 'ceil', 'floor', 'round', 'percentage', 'math.abs', 'math.percentage', 'math.round',
      'unit', 'unitless']);
    return pick([
      () => `${fade}(${shade()}, ${amount()})`,
      () => `adjust-hue(${shade()}, ${pick(['10', '10deg', '20px', '-30', '1rad', '400deg'])})`,
      () => `${one}(${shade()})`,
      () => `color.${ofColor}(${shade()})`,
      () => `mix(${shade()}, ${shade()}, ${amount()})`,
      () => `${change}(${shade()}, $${channel}: ${amount()})`,
      () => `${ofNumber}(${numeric(depth + 1)})`,
      () => `${pick(['min', 'max', 'comparable', 'math.max'])}(${pure(depth + 1)}, ${pure(depth + 1)})`,
      () => pick(['nth($list, 1)', 'nth($list, 1px)', 'index($list, 2)', 'append($list, 1/2)', 'join($list, 3)',
        'set-nth($list, -1%, 3)', 'set-nth($list, 2, 1/2)', 'nth(1 2, 2)']),
      () => `${pick(['length', 'type-of', 'inspect', 'list-separator', 'is-bracketed'])}(${any(depth + 1)})`,
      () => `${pick(['map-get', 'map-has-key', 'map-remove', 'map.get'])}($map, ${pick(['a', 'b', '1', '1/2'])})`,
      () => pick(['str-index("abcd", "c")', 'str-slice("abcd", 2)', 'str-slice("abcd", 2px, 3)',
        'string.slice("abcd", -2, -1px)', 'string.index("abcd", "x")']),
      () => `${pick(['to-upper-case', 'quote', 'unquote', 'str-length'])}(${text()})`,
      () => `hsl(${pick(['10', '10deg', '20px', '1rad'])}, ${amount()}, ${amount()})`,
      () => `${pick(['rgb', 'rgba'])}(${pick(['1', '10%', '2px'])}, 2, 3${pick(['', ', .5', ', 50%', ', 5px'])})`,
      () => `call(${pick(['get-function("one")', 'get-function("f")', 'meta.get-function("lighten"), red',
        'get-function("map-get"), $map'])}, 1)`,
    ])();
  };
  const name = () => pick(['p', 'q', 'r', '--s', 'p-#{$n}', '#{red}', '#{$c}-x', 'x-#{blue}']);
  const flags = () => pick(['', '', '', '', ' !default', ' !global', ' !default !default', ' !global !global',
    ' !default !global !default']);
  // The statements of a file, which can include the mixins `own`.
  const file = own => {
    const body = depth => times(1 + below(3), () => statement(depth + 1)).join('');
    const statement = depth => {
      const kind = depth > 3 ? below(5) : below(24);
      if (kind < 5) return `${name()}: ${rarely(6) ? any(0) : `meta.inspect(${any(0)})`};\n`;
      if (kind < 7) return `$${pick(['n', 'n', 'local', `g${below(9)}`])}: ${pure(0)}${flags()};\n`;
      if (kind < 9) return `@${pick(['warn', 'debug'])} ${any(0)};\n`;
      if (kind < 11) {
        return `${pick(['.a', '.b &', '&:hover', '.#{red}', '.x-#{$n}', 'e #{$c}'])} {\n${body(depth)}}\n`;
      }
      if (kind === 11) {
        const second = pick(['@elseif', '@else if', '@else if']);
        return `@if ${any(1)} {\n${body(depth)}} ${second} ${any(1)} { ${body(depth)}}\n`;
      }
      if (kind === 12) return `@each $n in ${pick(['1 2', '$list', '(1/2, 3)', '$list'])} {\n${body(depth)}}\n`;
      if (kind === 13) return `@for $n from 1 to ${pick(['3', '4', 'one(2)'])} {\n${body(depth)}}\n`;
      if (kind === 14) return `$i: 0; @while $i < 2 { $i: $i + 1; ${body(depth)}}\n`;
      if (kind < 18) return `@include ${pick(own)}(${pick(['', any(1), numeric(0), '1/2', '$list...'])});\n`;
      if (kind === 18) return `@include wrap { ${body(depth)} }\n`;
      if (kind === 19) return `@include wrap(${any(1)}) { ${body(depth)} }\n`;
      if (kind === 20) return `@media (a: ${pick(['1px', '$px', '#{red}', '1/2'])}) {\n${body(depth)}}\n`;
      if (kind === 21) return `@foo #{${pick(['red', '$n', '1/2'])}} { ${body(depth)}}\n`;
      if (kind === 22) return `@at-root .r { ${body(depth)}}\n`;
      return `p: { q: ${pure(0)}; r: ${pure(0)}; }\n`;
    };
    return body;
  };
  const shared = () => `@use 'sass:math'; @use 'sass:color'; @use 'sass:map'; @use 'sass:meta'; @use 'sass:string';
$n: ${pick(['1', '2', '1/2', '3'])}; $px: 4px; $_x-y: 5; $c: ${color()};
$list: ${pick(['1 2 3', '1/2 3', '(1, 2/3)', 'a, b'])}; $map: (a: 1, b: ${number()});
@function one($x: 1) { ${rarely(3) ? '@warn $x; ' : ''}@return ${pick(['$x', '$x', '$x/2', '1/2'])}; }
@function f($x, $y: ${any(2)}, $args...) {
  ${rarely(4) ? '@debug $x $y; ' : ''}@return ${pick(['$x', '$x $y', 'if($x, $y, $x)', 'type-of($x)'])};
}
@mixin wrap($x: ${numeric(2)}) { @content; }\n`;
  return {
    'a.scss': `@use 'b'; ${shared()}@mixin m($x: ${any(1)}, $rest...) { ${file(['b.o'])(1)} }\n`
      + `.main { ${file(['m', 'm', 'b.o'])(0)} }\n${rarely(2) ? "@import 'c', 'c';\n" : ''}`,
    'b.scss': `${shared()}@mixin o($x: ${numeric(1)}, $rest...) { ${file(['wrap'])(1)} }\n`,
    'c.scss': `${shared()}.c { ${file(['wrap'])(1)} }\n`,
  };
}

// Nested rules, at-rules, mixins with content, comments and blank lines.
const selectors = ['.a', '.b', 'x > y', '&:hover', '& .c', '.d &', '&-e', '.a, .b', '> .f', '+ g', '&.h, &.i',
  '.j &, .k', '%z', '#{".q"} r', '@at-root .m', '@at-root .n &', ':is(&, .w)', '~ .t'];
const queries = ['screen', 'print', '(min-width: 1px)', 'screen and (color)', 'not print', '(a: b), print',
  'only screen and (x: y)', 'screen, (c: d)', '(a) or (b)', 'not all and (z: 1)'];

export function nest({below, pick, times}) {
  let names = 0;
  // `inRule` says whether declarations have a style rule to be in.
  const block = (depth, inRule) => `{\n${times(1 + below(4), () => item(depth - 1, inRule)).join('')}}`;
  const item = (depth, inRule) => {
    const kind = below(12);
    if (depth > 0 && kind < 4) {
      const selector = pick(selectors);
      return `${!inRule && /&|^[>+~]/.test(selector) ? '.top' : selector} ${block(depth, true)}\n`;
    }
    if (depth > 0 && kind === 4) return `@media ${pick(queries)} ${block(depth, inRule)}\n`;
    if (depth > 0 && kind === 5) return `@supports (q: r) ${block(depth, inRule)}\n`;
    if (depth > 0 && kind === 6) return `@each $i in 1 2 ${block(depth, inRule)}\n`;
    if (depth > 0 && kind === 7) {
      return pick([
        () => `@at-root ${block(depth, false)}\n`,
        () => inRule ? `@include m ${block(depth, true)}\n` : `.i { @include m ${block(depth, true)} }\n`,
        () => `@foo bar ${block(depth, inRule)}\n`,
        () => `@if ${pick(['true', '&', 'false'])} ${block(depth, inRule)} @else ${block(depth, inRule)}\n`,
      ])();
    }
    if (kind === 8) return pick(['\n/* c1 */\n', '/* c2\n  * c3 */\n', '// s\n', '/* #{1 + 2} */\n']);
    if (!inRule) return '.l { p: q }\n';
    if (kind === 9) {
      return pick(['@extend %z !optional;\n', 'font: { a: 1; b: { c: 2 } }\n', '--v: {a:b};\n', 'u: &;\n']);
    }
    return `p${names++}: ${pick(['1', 'a b', 'null', '(1 null)', '"x"', '1px+2px'])};\n`;
  };
  const mixin = '@mixin m { m1: 1; @content; .mm { @content } }\n';
  return {'a.scss': mixin + times(2 + below(3), () => item(3, false)).join('')};
}

// Colors and numbers: how they are calculated and printed.
export function colors({below, pick, times}) {
  const byte = () => below(256);
  const percent = () => `${below(100)}${pick(['', '.5', '.25', '.333'])}%`;
  const hex = length => '#' + times(length, () => '0123456789abcdef'[below(16)]).join('');
  const color = depth => {
    const inner = () => color(depth - 1);
    switch (below(depth > 0 ? 22 : 7)) {
      case 0: return hex(3);
      case 1: return hex(6);
      case 2: return pick(['red', 'tomato', 'gray', 'white', 'black', 'teal']);
      case 3: return `rgb(${byte()}, ${byte()}, ${byte()})`;
      case 4: return `rgba(${byte()}, ${byte()}, ${byte()}, .${below(100)})`;
      case 5: return `hsl(${below(720) - 100}, ${percent()}, ${percent()})`;
      case 6: return `hsla(${below(360)}deg, ${percent()}, ${percent()}, .${below(10)})`;
      case 7: case 8: return `mix(${inner()}, ${inner()}, ${percent()})`;
      case 9: return `lighten(${inner()}, ${percent()})`;
      case 10: return `darken(${inner()}, ${percent()})`;
      case 11: return `saturate(${inner()}, ${percent()})`;
      case 12: return `desaturate(${inner()}, ${percent()})`;
      case 13: return `adjust-hue(${inner()}, ${below(500) - 250}deg)`;
      case 14: return `rgba(${inner()}, .${below(100)})`;
      case 15: return `invert(rgb(${byte()}, ${byte()}, ${byte()}), ${percent()})`;
      case 16: return `${pick(['grayscale', 'complement'])}(${inner()})`;
      case 17: {
        const channel = pick(['red', 'lightness', 'saturation', 'alpha', 'blue']);
        return `scale-color(${inner()}, $${channel}: ${pick(['', '-'])}${percent()})`;
      }
      case 18: return `adjust-color(${inner()}, $${pick(['red', 'green', 'blue'])}: ${below(200) - 100})`;
      case 19: return `adjust-color(${inner()}, $${pick(['lightness', 'saturation'])}: ${below(200) - 100}%)`;
      case 20: {
        const channel = ['lightness: 20%', 'hue: 40', 'red: 12.5', 'alpha: .4', 'saturation: 33%', 'green: 300'];
        return `change-color(${inner()}, $${pick(channel)})`;
      }
      default: return `${pick(['opacify', 'transparentize'])}(${inner()}, .${below(10)})`;
    }
  };
  const x = color(2);
  const value = pick([x, x, `hue(${x}) saturation(${x}) lightness(${x})`,
    `red(${x}) green(${x}) blue(${x}) alpha(${x})`, `${x} == ${color(1)}`,
    `color.channel(${x}, "red", $space: rgb)`, `color.channel(${x}, "lightness", $space: hsl)`,
    `color.channel(${x}, "whiteness", $space: hwb)`]);
  return {'a.scss': `@use "sass:color";\na { p: ${value} }\n`};
}

export function numbers({below, rarely, pick, times}) {
  // Smaller than 2^53, above which the JavaScript build of Dart Sass prints
  // other digits than the native build does.
  const digits = length => times(length, () => below(10)).join('');
  // A small divisor would make a number above that limit too.
  const number = (small = true) => {
    const text = pick([
      () => digits(1 + below(7)),
      () => '.' + digits(1 + below(14)),
      () => `${digits(1 + below(7))}.${digits(1 + below(14))}`,
      () => `${digits(1)}.${digits(2)}e${pick(small ? ['', '+', '-', '-1', '-2'] : ['', '+'])}${below(8)}`,
      () => '0.' + '9'.repeat(below(14) + 1),
      () => String(below(1000) / 8),
      () => `0.${'0'.repeat(below(small ? 12 : 2))}${digits(3)}`,
      () => String(below(50)),
    ])();
    return (rarely(4) ? '-' : '') + text;
  };
  const value = () => {
    const a = number() + pick(['', '', 'px', '%', 'em']), b = number(false);
    return pick([a, a, `(${a})`, `${a} * ${b}`, `${a} + ${b}`, `math.div(${a}, ${b})`, `${a} % ${b}`,
      `math.round(${a})`, `math.floor(${a})`, `-(${a})`, `meta.inspect(${a})`, `math.percentage(${b})`,
      `"#{${a}}"`, `${a}+${b}`, `${a}-${b}`, `${a} -${b}`, `calc(${a.replace(/[\d.]$/, '$&px')} + 1vw)`, `calc(${a} * ${b})`,
      `math.min(${a}, ${b})`]);
  };
  const lines = times(12, i => `  p${i}: ${value()};\n`).join('');
  return {'a.scss': `@use "sass:math";\n@use "sass:meta";\na {\n${lines}}\n`};
}

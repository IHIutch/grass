// @extend: within one file, across media queries and across modules.
const simple = ['.a', '.b', '.c', '.d', '%p', '%q', 'x', 'y', '#i', '.b'];
const more = ['.a', '.b', '.c', '%p', ':hover', '[k]', ':not(.a)', ':not(.b .c)', ':is(.a, .c)', '::before'];
const targets = ['.a', '.b', '.c', '.d', '%p', '%q', 'x', '.a', '%p', ':hover'];

function selectors({below, rarely, pick}) {
  const compound = () => pick(simple) + (rarely(3) ? pick(more) : '');
  const complex = () => {
    const parts = below(7);
    let out = compound();
    if (parts >= 4) out += pick([' ', ' ', ' > ', ' + ', ' ~ ']) + compound();
    if (parts === 6) out += pick([' ', ' > ', ' ~ ']) + compound();
    return out;
  };
  let out = complex();
  while (rarely(5)) out += ', ' + complex();
  return out;
}

const extend = ({pick, rarely}) => ` @extend ${pick(targets)}${rarely(9) ? '' : ' !optional'};`;

export function extendOneFile(r) {
  const {below, rarely, pick, times} = r;
  const rules = times(2 + below(5), i => {
    let body = `w: r${i};`;
    while (below(5) < 3) body += extend(r);
    if (rarely(4)) {
      body += ` ${pick(['&', '.n &', '& .n', '> .n'])} { v: 1; ${rarely(3) ? '@extend .a !optional;' : ''} }`;
    }
    const rule = `${selectors(r)} { ${body} }`;
    return rarely(16) ? `@media print { ${rule} }` : rule;
  });
  return {'a.scss': rules.join('\n') + '\n'};
}

export function extendModules(r) {
  const {below, rarely, pick, times} = r;
  const names = ['a', 'm1', 'm2', 'm3', 'm4', 'm5'].slice(0, 2 + below(4));
  const files = {};
  names.forEach((name, i) => {
    let text = '';
    names.slice(i + 1).forEach((other, j) => {
      if (rarely(2) || (j === 0 && !rarely(3))) text += `${pick(['@use', '@use', '@forward'])} "${other}";\n`;
    });
    times(1 + below(3), k => {
      let body = `w: ${name}${k};`;
      while (below(5) < 2 && !rarely(3)) body += extend(r);
      const rule = `${selectors(r)} { ${body} }`;
      text += (rarely(16) ? `@media print { ${rule} }` : rule) + '\n';
    });
    files[`${name}.scss`] = text;
  });
  return files;
}

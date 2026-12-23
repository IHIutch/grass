// CSS that is loaded in other places: `@import` in a block and `load-css()`.
const selectors = ['.a', '.b', 'x > y', '.a, .b', '%p', '.c .a', '.a.b', 'x', '&:hover', '&-e', '.n &', '> .a', '& + &'];
const queries = ['screen', 'print', '(a: b)', 'screen and (c: d)', 'not print', '(a: b), print'];
const names = ['x', 'y'];

// What a file holds. `loads` makes a statement that loads another one, for a
// block or for the top level.
export function statements(r, loads, extending = 3) {
  const {below, rarely, pick, times} = r;
  let id = 0;
  const value = () => pick([`${++id}`, `inspect($${pick(names)})`, `if(variable-exists(${pick(names)}), 1, 2)`, `a ${++id}`]);
  const assign = () => `$${pick(names)}: ${++id}${rarely(4) ? ' !default' : ''}${rarely(6) ? ' !global' : ''};`;
  // `inRule` says whether declarations have a rule to be in.
  const item = (depth, inRule, inBlock) => {
    const block = (rule = inRule) => `{ ${times(1 + below(3), () => item(depth - 1, rule, true)).join(' ')} }`;
    const selector = () => {
      const selector = pick(selectors);
      return !inRule && /&|^[>+~]/.test(selector) ? '.t' : selector;
    };
    const kind = below(depth > 0 ? 14 : 6);
    if (kind === 0) return loads(inBlock);
    if (kind === 1) return assign();
    if (kind === 2) return pick(['/* c */', '/* d\n  * e */', '/*! f */', '\n/* g */\n', '@import "u.css";']);
    if (kind < 6) {
      if (!inRule) return `.l { p: ${value()} }`;
      if (rarely(extending)) return `@extend ${pick(['.a', '.b', '%p', 'x'])} !optional;`;
      return `p${++id}: ${value()};`;
    }
    if (kind < 9) return `${selector()} ${block(true)}`;
    if (kind === 9) return `@media ${pick(queries)} ${block()}`;
    if (kind === 10) return pick([`@supports (q: r) ${block()}`, `@foo bar ${block()}`, `@at-root ${selector().replace(/^> /, '')} ${block(true)}`]);
    if (kind === 11) return inRule ? `@include m ${block()}` : `.i { @include m ${block(true)} }`;
    if (kind === 12) return pick(['@keyframes k { from { a: b } 50% { c: d } }', '@font-face { a: b }', '@baz;']);
    return `${selector()} { ${loads(true)} ${item(depth - 1, true, true)} }`;
  };
  return (count, depth) => times(count, () => item(depth, false, false)).join('\n');
}

export function placed(r) {
  const {below, rarely, pick, times} = r;
  // Later files only load those before them. Parts are imported, and modules
  // are used or loaded.
  const files = {}, parts = [], modules = [];
  const file = (name, module) => {
    let text = '';
    if (module) {
      text += '@use "sass:meta";\n';
      for (const m of modules) if (rarely(4)) text += `${rarely(3) ? '/* before */\n' : ''}@use "${m}";\n`;
      text += `${names.map(name => `$${name}: ${name} !default;`).join(' ')}\n@mixin m { mm: 1; @content; }\n`;
    }
    const load = module => {
      const set = rarely(8) ? `, $with: (${pick(names)}: w${below(9)})` : '';
      return `@include meta.load-css("${module}"${set});`;
    };
    const loads = inBlock => {
      const part = inBlock && parts.length && !rarely(3);
      if (part) return `@import "${pick(parts)}"${rarely(6) ? `, "${pick(parts)}"` : ''};`;
      return modules.length ? load(pick(modules)) : '.none { a: b }';
    };
    const make = statements(r, loads, pick([3, 12]));
    files[`${name}.scss`] = `${text}${make(1 + below(3), name === 'a' ? 3 : 2)}\n`;
    (module ? modules : parts).push(name);
  };
  times(1 + below(2), i => file(`m${i}`, true));
  times(1 + below(2), i => file(`p${i}`, false));
  if (rarely(2)) file('n', true);
  file('a', true);
  // The entry comes first.
  return {'a.scss': files['a.scss'], ...files};
}

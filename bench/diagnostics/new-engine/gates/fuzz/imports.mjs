// `@import` of files that use modules, at the top level and in blocks.
import {statements} from './load.mjs';

const names = ['x', 'y', 'p-x'], functions = ['f', 'g', 'p-f'], mixins = ['m', 'n', 'p-m'];

// What names mean there.
export function imports(r) {
  const {below, rarely, pick, times} = r;
  // Later files only load those before them.
  const files = {}, parts = [], modules = [];
  let id = 0;
  const forward = m => {
    const how = pick(['', '', '', ' as p-*', ' show $x, f, m', ' hide $x, f, m', ' as p-* hide $p-x']);
    const set = rarely(5) ? ` with ($${pick(names.slice(0, 2))}: w${++id}${rarely(2) ? ' !default' : ''})` : '';
    return `@forward "${m}"${how}${set};\n`;
  };
  // `kind` is what the file is: a module, a part that uses modules, or a part
  // that does not.
  const file = (name, kind) => {
    let text = '';
    const spaces = [];
    if (kind !== 'plain') {
      if (rarely(9)) text += `$${pick(names)}: early !default;\n`;
      text += '@use "sass:meta";\n';
      if (rarely(4)) text += '@use "sass:math" as mm;\n';
      for (const m of modules) {
        if (kind === 'module' && rarely(2) || kind === 'part' && rarely(8)) continue;
        if (rarely(6)) text += '/* before */\n';
        const does = below(6);
        if (does < 3) text += forward(m);
        if (does > 1) {
          const star = rarely(3);
          text += `@use "${m}"${star ? ' as *' : ''};\n`;
          if (!star) spaces.push(m);
        }
      }
    }
    const value = () => {
      const v = pick(names);
      const kinds = [`if(variable-exists(${v}), $${v}, none)`, `if(global-variable-exists(${v}), 1, 2)`,
        `${pick(functions)}(${++id})`, `if(function-exists(${pick(functions)}), 1, 2)`, `${++id}`];
      if (spaces.length) kinds.push(`${pick(spaces)}.$x`, `${pick(spaces)}.f()`);
      return pick(kinds);
    };
    const assign = () => {
      if (rarely(9) && spaces.length) return `${pick(spaces)}.$x: ${++id};`;
      return `$${pick(names)}: ${++id}${rarely(3) ? ' !default' : ''}${rarely(8) ? ' !global' : ''};`;
    };
    const block = depth => `{ ${times(1 + below(3), () => inside(depth - 1)).join(' ')} }`;
    const include = () => {
      const m = pick(mixins);
      return `@if mixin-exists(${m}) { @include ${m}${rarely(3) ? ` { c: ${value()} }` : ''}; }`;
    };
    const inside = depth => {
      const kind = below(depth > 0 ? 9 : 5);
      if (kind < 3) return `v${++id}: ${value()};`;
      if (kind === 3) return assign();
      if (kind === 4) return include();
      if (kind < 7 && parts.length) return `@import "${pick(parts)}";`;
      return `${pick(['.a', '.b', '&:c', '@media print'])} ${block(depth)}`;
    };
    const outside = () => {
      const kind = below(10);
      if (kind < 2) return assign();
      if (kind < 4 && parts.length) return `@import "${pick(parts)}";`;
      if (kind === 4) return `@function ${pick(functions)}($n: 1) { @return ${name} $n ${value()}; }`;
      if (kind === 5) return `@mixin ${pick(mixins)} { u: ${value()}; ${assign()} @content; }`;
      if (kind === 6) return `.o { ${include()} }`;
      return `${pick(['.a', '.b', '.d .e'])} ${block(2)}`;
    };
    if (kind === 'module') {
      text += `$x: ${name} !default; ${rarely(2) ? '$y: 1 !default;' : ''}\n`;
      text += `@function f($n: 1) { @return ${name}-f $n $x; }\n@mixin m { mm: ${name} $x; @content; }\n`;
      if (rarely(2)) text += `.${name} { w: $x; }\n`;
    }
    text += times((kind === 'module' ? 0 : 2) + below(4), outside).join('\n');
    files[`${name}.scss`] = `${text}\n`;
    (kind === 'module' ? modules : parts).push(name);
  };
  times(1 + below(2), i => file(`m${i}`, 'module'));
  file('p0', 'part');
  if (rarely(2)) file('p1', pick(['part', 'plain']));
  if (rarely(4)) file('m9', 'module');
  file('a', pick(['part', 'plain', 'plain']));
  return {'a.scss': files['a.scss'], ...files};
}

// Where their CSS goes.
export function importsCss(r) {
  const {below, rarely, pick, times} = r;
  const files = {}, parts = [], modules = [];
  const file = (name, uses, module) => {
    let text = '';
    if (uses) {
      text += '@use "sass:meta";\n';
      for (const m of modules) {
        if (!rarely(3)) text += `${rarely(3) ? '/* before */\n' : ''}@${pick(['use', 'forward'])} "${m}";\n`;
      }
    }
    if (module) text += '$x: x !default; $y: y !default;\n@mixin m { mm: 1; @content; }\n';
    else if (name === 'a') text += '$x: 1; $y: 2;\n@mixin m { mm: 1; @content; }\n';
    const loads = () => {
      if (!parts.length) return '.none { a: b }';
      return `@import "${pick(parts)}"${rarely(8) ? `, "${pick(parts)}"` : ''};`;
    };
    const make = statements(r, loads, pick([3, 12]));
    files[`${name}.scss`] = `${text}${make(1 + below(3), name === 'a' ? 3 : 2)}\n`;
    (module ? modules : parts).push(name);
  };
  times(1 + below(2), i => file(`m${i}`, rarely(2), true));
  file('p0', true);
  if (rarely(2)) file('p1', rarely(2));
  file('a', rarely(2));
  return {'a.scss': files['a.scss'], ...files};
}

// Mixins and functions that blocks define, and references to them.

const names = ['x', 'y', 'z'], functions = ['f', 'g'], mixins = ['m', 'n'];

export function callables(r) {
  const {below, rarely, pick, times} = r;
  const files = {}, parts = [], modules = [];
  let id = 0;
  const file = (name, kind) => {
    // A part without `@use` can't name the modules.
    const plain = kind === 'part' && rarely(2), used = plain ? [] : modules;
    // Whether a content block is around what comes next, which may not define
    // anything.
    let held = false;
    // `d` is how deep calls may still go. Only callables have the variable.
    const read = () => {
      const v = pick(names);
      return `if(variable-exists(${v}), $${v}, none)`;
    };
    const depth = body => (body ? '$d - 1' : `${1 + below(3)}`);
    const value = body => {
      const f = pick(functions), kind = below(12);
      const wrap = text => (body ? `if($d > 0, ${text}, end)` : text);
      if (kind < 4) return read();
      if (kind < 7) return wrap(`${f}(${depth(body)}${rarely(2) ? `, ${read()}` : ''})`);
      if (kind === 7) return `function-exists(${f}) mixin-exists(${pick(mixins)})`;
      if (kind === 8) return wrap(`if(function-exists(${f}), call(get-function(${f}), ${depth(body)}), no)`);
      if (kind === 9) return wrap(`if($ref, call($ref, ${depth(body)}), no)`);
      if (kind === 10 && used.length) {
        const m = pick(used);
        return wrap(`if(${m}.$ref, call(${m}.$ref, ${depth(body)}), no)`);
      }
      return `${++id}`;
    };
    const assign = body => {
      const flag = rarely(4) ? ' !default' : rarely(8) ? ' !global' : '';
      return `$${pick(names)}: ${rarely(2) ? value(body) : ++id}${flag};`;
    };
    const content = (body, deep) => {
      if (!rarely(3)) return ';';
      const using = rarely(2) ? ` using ($${pick(names)})` : '', outer = held;
      held = !rarely(20);
      const all = times(1 + below(2), () => inside(body, deep - 1));
      held = outer;
      return `${using} { ${all.join(' ')} }`;
    };
    const include = (body, deep) => {
      const m = pick(mixins), kind = below(4), guard = body ? '$d > 0 and ' : '';
      if (kind < 2) return `@if ${guard}mixin-exists(${m}) { @include ${m}(${depth(body)})${content(body, deep)} }`;
      if (kind === 2) {
        const args = `${depth(body)}${rarely(3) ? `, $${pick(names)}: ${++id}` : ''}`;
        return `@if ${guard}mixin-exists(${m}) { @include meta.apply(meta.get-mixin(${m}), ${args})${content(body, deep)} }`;
      }
      return `@if ${guard}$mix { @include meta.apply($mix, ${depth(body)})${content(body, deep)} }`;
    };
    const parameters = () => {
      const some = names.filter(() => rarely(3));
      return ['$d: 0', ...some.map(n => `$${n}: ${rarely(2) ? read() : ++id}`)].join(', ');
    };
    const define = () => {
      if (rarely(2)) {
        const steps = times(below(3), () => (rarely(4) ? `@each $${pick(names)} in 1 2 { ${assign(true)} }` : assign(true)));
        return `@function ${pick(functions)}(${parameters()}) { ${steps.join(' ')} @return ${value(true)} ${read()}; }`;
      }
      const steps = times(1 + below(3), () => inside(true, 1));
      const uses = rarely(2) ? ` @content${rarely(2) ? `(${read()})` : ''};` : '';
      return `@mixin ${pick(mixins)}(${parameters()}) { ${steps.join(' ')}${uses} }`;
    };
    const keep = () => {
      const f = pick(functions), m = pick(mixins);
      if (rarely(2)) return `$ref: if(function-exists(${f}), get-function(${f}), null) !global;`;
      return `$mix: if(mixin-exists(${m}), meta.get-mixin(${m}), null) !global;`;
    };
    // `deep` is how far blocks may still nest.
    const inside = (body, deep) => {
      const kind = below(deep > 0 ? 13 : 9);
      if (kind < 3) return `v${++id}: ${value(body)};`;
      if (kind < 5) return assign(body);
      if (kind < 7) return include(body, deep);
      if (kind === 7) return body ? `w${++id}: ${read()};` : keep();
      if (kind === 8) return `@if ${rarely(2) ? `variable-exists(${pick(names)})` : 'true'} { ${assign(body)} }`;
      if (kind === 9 && !body && !held && parts.length) return `@import "${pick(parts)}";`;
      if (kind === 10 && used.length) return `@include meta.load-css("${pick(used)}");`;
      if (body) return `.i { ${times(1 + below(2), () => inside(body, deep - 1)).join(' ')} }`;
      return block(deep);
    };
    const block = deep => {
      const rule = pick(['.a', '.b', '&:c', ...(deep === 3 ? [] : ['@media print', '@at-root .r', '@supports (a: b)'])]);
      const all = times(2 + below(4), () => (!held && rarely(3) ? define() : inside(false, deep - 1)));
      return `${rule.replace(/^&/, deep === 3 ? '.d' : '&')} { ${all.join(' ')} }`;
    };
    const outside = () => {
      const kind = below(9);
      if (kind === 0) return `$${pick(names)}: ${++id};`;
      if (kind === 1) return define();
      if (kind === 2 && parts.length && !rarely(3)) return `@import "${pick(parts)}";`;
      return block(3);
    };
    let text = plain ? '' : ['sass:meta', ...used].map(m => `@use "${m}";\n`).join('');
    if (kind !== 'part') text += '$ref: null; $mix: null;\n';
    text += times(kind === 'part' ? 1 + below(3) : 2 + below(4), () => {
      return kind === 'part' ? (rarely(2) ? define() : assign(false)) : outside();
    }).join('\n');
    files[`${name}.scss`] = `${text}\n`;
    (kind === 'module' ? modules : parts).push(name);
  };
  times(below(2), i => file(`m${i}`, 'module'));
  times(below(3), i => file(`p${i}`, 'part'));
  file('a', 'main');
  return {'a.scss': files['a.scss'], ...files};
}

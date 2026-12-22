// Variables: loops over numbers, functions that read and write globals, and
// the scopes that rules, mixins, content blocks and loops open.
export function loops({below, rarely, pick, times}) {
  const variables = ['$i', '$x', '$y', '$z'];
  const number = () => pick(['1', '2', '3', '0', '5', '.5', '2px', '1px']);
  const value = depth => {
    if (depth === 0 || rarely(3)) return pick([() => pick(variables), number])();
    return `(${value(depth - 1)} ${pick(['+', '-', '*', '%', '+'])} ${value(depth - 1)})`;
  };
  const condition = () => {
    const first = `${pick(variables)} ${pick(['<', '>', '<=', '>=', '==', '!='])} ${value(1)}`;
    if (!rarely(4)) return first;
    return `${first} ${pick(['and', 'or'])} ${pick(variables)} ${pick(['<', '>'])} ${number()}`;
  };
  const statement = (ifs, whiles) => {
    const kind = below(6);
    if (kind === 0 && ifs < 2) {
      const other = rarely(2) ? '' : `@else { ${statement(ifs + 1, whiles)} }`;
      return `@if ${condition()} { ${statement(ifs + 1, whiles)} } ${other}`;
    }
    if (kind === 1 && whiles < 1) {
      return `$j: ${below(3)}; @while $j < 3 { ${statement(ifs, whiles + 1)} $j: $j + 1; }`;
    }
    const variable = pick(variables.slice(1));
    return `${variable}: ${rarely(2) ? `${variable} + ` : ''}${value(2)};`;
  };
  const body = times(1 + below(4), () => statement(0, 0)).join(' ');
  return {'a.scss': `@function f($x, $y) {
  $z: ${number()}; $i: 0; ${rarely(3) ? '$t: 1;' : ''}
  @while $i < ${1 + below(5)} { ${body} $i: $i + 1; }
  @return inspect($x $y $z $i);
}
a { b: f(1, 2); c: f(2px, 3); d: f(1, 1) }
`};
}

export function globals({below, rarely, pick, times}) {
  // $z is this file's, that of a module used "as *", or that of module "m".
  const mode = pick(['own', 'star', 'named']);
  const z = mode === 'named' ? 'm.$z' : '$z';
  const functions = ['f', 'g', 'h'];
  const fallback = () => pick(['', ' !default']);
  const global = () => pick(['$x', '$y', z]);
  const literal = () => pick(['null', '1', '2', '3', '(a: 1, b: 2)', 'a b', 'red', '1px']);
  // An expression that can use these locals and call these functions.
  const value = (depth, locals, callable) => {
    const inner = () => value(depth - 1, locals, callable);
    switch (below(depth > 0 ? 10 : 4)) {
      case 0: case 1: return global();
      case 2: return locals.length ? `$${pick(locals)}` : global();
      case 3: return pick(['1', '2', 'null']);
      case 4: return callable.length ? `${pick(callable)}(${inner()})` : global();
      case 5: return `(${inner()} ${inner()})`;
      case 6: return `if(${inner()}, ${inner()}, ${inner()})`;
      case 7: return `inspect(${inner()})`;
      case 8: {
        const exists = pick(['global-variable-exists', 'variable-exists', 'function-exists', 'mixin-exists']);
        return `${exists}(${pick(['x', 'y', 'z', 'late', 'f', 'h', 'mi'])})`;
      }
      default: return `(${inner()} == ${inner()})`;
    }
  };
  const assign = (locals, callable, flag) => {
    const name = pick(['x', 'y', 'z', 'x', 'y', 'late']);
    const target = name === 'z' ? z : `$${name}`;
    return `${target}: ${value(1, locals, callable)}${fallback()}${target === 'm.$z' ? '' : flag};`;
  };
  const body = (depth, locals, callable) => {
    const inner = extra => body(depth - 1, [...locals, ...extra], callable);
    return times(1 + below(3), () => {
      switch (below(depth > 0 ? 8 : 5)) {
        case 0: case 1: case 2: return assign(locals, callable, ' !global');
        case 3: {
          const set = `$l: ${value(1, locals, callable)};`;
          locals = [...locals, 'l'];
          return set;
        }
        case 4: return `$${pick(['x', 'y'])}: ${value(1, locals, callable)}${fallback()};`;
        case 5: return `@if ${value(1, locals, callable)} { ${inner([])} } @else { ${inner([])} }`;
        case 6: {
          const step = rarely(2) ? inner(['i'])
            : `$${pick(['x', 'y'])}: $i${fallback()}${pick(['', ' !global'])};`;
          return `$i: 0; @while $i < ${below(4)} { $i: $i + 1; ${step} }`;
        }
        default: return `@each $q in ${global()} { ${inner(['q'])} }`;
      }
    }).join(' ');
  };
  let text = {own: `$z: ${literal()};\n`, star: '@use "m" as *;\n', named: '@use "m";\n'}[mode];
  text += `$x: ${literal()}; $y: ${literal()};\n`;
  functions.forEach((name, i) => {
    const earlier = functions.slice(0, i);
    text += `@function ${name}($a: ${global()}) { ${body(2, ['a'], earlier)} `;
    text += `@return ${value(2, ['a'], earlier)}; }\n`;
  });
  times(6, i => {
    const call = `inspect(${pick(functions)}(${pick(['', '1', global()])}))`;
    text += `a${i} { p: ${call}; q: ${call}; r: inspect($x $y ${z}); }\n`;
    text += pick([
      () => assign([], functions, ''),
      () => assign([], functions, ''),
      () => assign([], functions, ''),
      () => `@if ${global()} { ${assign([], functions, '')} }`,
      () => '@mixin mi { b: c }',
      () => `@function ${pick(functions)}($a: 1) { @return ${value(1, ['a'], [])}; }`,
    ])() + '\n';
  });
  return mode === 'own' ? {'a.scss': text} : {'a.scss': text, 'm.scss': `$z: ${literal()};\n`};
}

export function scopes({below, rarely, pick, times}) {
  // Few names and many flags in some cases, so that they meet.
  const names = pick([['x', 'y', 'z', 'w'], ['x', 'y'], ['x']]), odds = pick([12, 3]);
  let id = 0;
  const fallback = () => rarely(odds) ? ' !default' : '';
  const value = () => {
    id++;
    return pick([`${id}`, `${id}`, 'null', `$${pick(names)}`, `inspect($${pick(names)})`]);
  };
  const asks = name => pick([`variable-exists(${name})`, `variable-exists("#{${name}}")`,
    `call(get-function(variable-exists), ${name})`, `global-variable-exists(${name})`, `v.variable-exists($name: ${name})`]);
  const show = () => {
    id++;
    const seen = name => rarely(odds) ? asks(name) : `if(variable-exists(${name}), inspect($${name}), none)`;
    return `p${id}: ${id} ${names.filter(() => rarely(2)).map(seen).join(' ')};`;
  };
  const condition = () => pick(['true', 'false', `$${pick(names)} == ${below(9)}`, `$${pick(names)}`]);
  const assign = () => `$${pick(names)}: ${value()}${fallback()};`;
  // Statements, which can use @content inside a mixin that has it.
  const body = (depth, content) => times(1 + below(3), () => {
    const inner = () => body(depth - 1, content);
    switch (below(depth > 0 ? 12 : 5)) {
      case 0: case 1: case 2: {
        return `$${pick(names)}: ${value()}${fallback()}${rarely(odds) ? ' !global' : ''};`;
      }
      case 3: case 4: return show();
      case 5: return `@if ${condition()} { ${inner()} }${rarely(2) ? ` @else { ${inner()} }` : ''}`;
      case 6: return `@each $${pick(['q', ...names])} in a b { ${inner()} }`;
      case 7: return `@for $${pick(['q', ...names])} from 1 through ${1 + below(2)} { ${inner()} }`;
      case 8: return `$i${depth}: 0; @while $i${depth} < 2 { $i${depth}: $i${depth} + 1; ${inner()} }`;
      case 9: return `n${++id} { ${inner()} }`;
      case 10: {
        if (content) return `@content${rarely(2) ? `(${value()})` : ''};`;
        const using = `using ($${pick(['q', ...names])}: ${value()})`;
        return `@include m2 ${using} { ${body(depth - 1, false)} }`;
      }
      default: return `@include m1(${value()});`;
    }
  }).join(' ');
  const star = rarely(odds) ? {'m.scss': names.map(name => rarely(2) ? '' : `$${name}: m${below(9)};`).join(' ')} : null;
  let text = `@use "sass:meta" as v;\n${star ? '@use "m" as *;\n' : ''}`;
  text += names.map(name => rarely(odds) ? '' : `$${name}: ${below(9)}${star ? fallback() : ''};`).join(' ') + '\n';
  text += `@mixin m1($${pick(['a', ...names])}: 1) { ${body(0, false)} }\n@mixin m2 { ${body(1, true)} @content; }\n`;
  times(4, i => {
    const rule = depth => `r${i} { ${body(depth, false)} }`;
    text += pick([
      () => rule(3),
      () => `@if ${condition()} { ${rule(2)} ${assign()} }`,
      () => `@each $${pick(['q', ...names])} in 1 2 { ${assign()} ${rule(2)} ${assign()} }`,
      () => assign(),
    ])() + '\n';
  });
  return {'a.scss': `${text}end { ${show()} ${show()} }\n`, ...star};
}

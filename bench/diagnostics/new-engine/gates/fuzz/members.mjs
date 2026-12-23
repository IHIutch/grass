// Maps that are too long to look at every entry, and files that forward what
// others forward.

// Keys that are equal although they are written in other ways.
const alike = [['1', '1.0', '1.000000000001'], ['1in', '96px', '2.54cm'], ['red', '#f00', 'rgb(255, 0, 0)'], ['"a"', 'a', "'a'"],
  ['(1 2)', '(1.0 2)'], ['()', 'map.remove((q: 1), q)'], ['null'], ['true', 'not false'], ['1px', '1.0px'], ['1%', '100% * .01'],
  ['(x: 1)', '(x: 1.0)'], ['math.div(1, 2)', '.5'], ['calc(1px + 1%)', 'calc(1px + 1%)']];

export function bigMaps({below, rarely, pick, times}) {
  const key = () => rarely(3) ? pick(pick(alike)) : pick([`k${below(70)}`, `"k${below(70)}"`, `${below(70)}`, `${below(70)}px`]);
  const written = new Set();
  let id = 0;
  const literal = () => {
    // Without a repeated key it is more often valid.
    const taken = new Set(), careless = rarely(8), entries = [];
    for (let i = pick([0, 3, 15, 16, 17, 18, 33, 60]) + below(3); i > 0; i--) {
      const k = key(), at = alike.findIndex(a => a.includes(k)), same = at < 0 ? k.replace(/"/g, '') : `=${at}`;
      if (taken.has(same) && !careless) continue;
      taken.add(same);
      written.add(k);
      entries.push(`${k}: ${rarely(9) ? `(k1: ${++id}, j: ${key()})` : ++id}`);
    }
    return entries.length ? `(${entries.join(', ')})` : '()';
  };
  const maps = ['$a', '$b', '$c'];
  const map = depth => depth === 0 || rarely(3) ? pick(maps) : pick([
    () => `map.merge(${map(depth - 1)}, ${map(depth - 1)})`,
    () => `map.deep-merge(${map(depth - 1)}, ${map(depth - 1)})`,
    () => `map.set(${map(depth - 1)}, ${key()}, s${++id})`,
    () => `map.remove(${map(depth - 1)}, ${key()}, ${key()})`,
    () => `map.merge(${map(depth - 1)}, ${literal()})`,
  ])();
  const some = () => rarely(3) ? key() : pick([...written, '1']);
  const use = () => pick([
    () => `inspect(${map(2)})`, () => `inspect(map.keys(${map(2)}))`, () => `inspect(map.get(${map(1)}, ${some()}))`,
    () => `map.has-key(${map(1)}, ${some()})`, () => `${map(1)} == ${map(1)}`, () => `length(${map(2)})`,
    () => `inspect(map.get(${map(1)}, ${some()}, k1))`,
  ])();
  const lines = [...maps.map(name => `${name}: ${literal()};`),
    ...times(2 + below(4), i => rarely(4) ? `$${pick(['a', 'b', 'c'])}: ${map(2)};` : `.u${i} { p: ${use()} }`),
    // The first maps must still be what they were.
    '.z { p: inspect($a) inspect($b) }'];
  return {'a.scss': `@use "sass:map";\n@use "sass:math";\n${lines.join('\n')}\n`};
}

export function forwards({below, rarely, pick, times}) {
  const files = {}, made = [];
  const kinds = ['$', 'f', 'm'];
  const names = ['x', 'y', 'z', 'w', 'x-y', '_p'];
  let id = 0;
  const define = (kind, name) => ({
    $: `$${name}: ${++id}${rarely(2) ? ' !default' : ''};`,
    f: `@function ${name}() { @return f${++id}; }`,
    m: `@mixin ${name} { m: ${++id} }`,
  })[kind];
  const read = (member, ns) => {
    const kind = member[0], name = member.slice(1), at = ns ? `${ns}.` : '';
    return {$: `p: ${at}$${name};`, f: `p: ${at}${name}();`, m: `@include ${at}${name};`}[kind];
  };
  // `all` holds the members that others see, and where each comes from.
  const file = name => {
    const all = new Map(), lines = [], own = [];
    for (let i = made.length ? below(5) : 0; i > 0; i--) {
      const from = pick(made);
      const seen = [...from.all.keys()];
      const prefix = rarely(5) ? pick(['q-', 'x-', '_']) : '';
      let passes = () => true, limit = '';
      if (seen.length && rarely(4)) {
        const show = rarely(2);
        // One name stands for a function and a mixin.
        const plain = m => m[0] === '$' ? m : m.slice(1);
        const listed = new Set(times(1 + below(2), () => pick(seen)).map(m => plain(m[0] + prefix + m.slice(1))));
        passes = m => listed.has(plain(m)) === show;
        limit = ` ${show ? 'show' : 'hide'} ${[...listed].join(', ')}`;
      }
      const next = seen.map(m => [m[0] + prefix + m.slice(1), from.all.get(m)]).filter(([m]) => passes(m));
      const clash = next.some(([m, origin]) => all.has(m) && all.get(m) !== origin);
      if (clash && !rarely(15)) continue;
      next.forEach(([m, origin]) => all.set(m, origin));
      lines.push(`@forward "${from.name}"${prefix ? ` as ${prefix}*` : ''}${limit};`);
    }
    // Half of the files that forward something do nothing else.
    if (!lines.length || rarely(2)) {
      for (const from of made) if (rarely(5)) lines.push(`@use "${from.name}" as *;`);
      for (let i = 1 + below(5); i > 0; i--) {
        const member = pick(kinds) + pick(names);
        lines.push(define(member[0], member.slice(1)));
        own.push(member);
      }
      for (const member of own) all.set(member, `${name} ${member}`);
    }
    files[`${name}.scss`] = `${lines.join('\n')}\n`;
    const visible = [...all].filter(([member]) => !/^.[-_]/.test(member));
    made.push({name, all: new Map(visible)});
  };
  times(3 + below(6), i => file(`m${i}`));
  const uses = [], body = [], global = new Map();
  for (const from of made) {
    if (rarely(3)) continue;
    const seen = [...from.all.keys()];
    const star = rarely(3) && !seen.some(m => global.has(m) && global.get(m) !== from.all.get(m));
    if (star) seen.forEach(m => global.set(m, from.all.get(m)));
    const variables = seen.filter(m => m[0] === '$');
    const set = variables.length && rarely(8) ? ` with (${pick(variables)}: c)` : '';
    uses.push(`@use "${from.name}"${star ? ' as *' : ''}${set};`);
    for (const member of seen) if (!rarely(3)) body.push(`.${from.name} { ${read(member, star ? '' : from.name)} }`);
    if (variables.length && rarely(3)) body.splice(below(body.length + 1), 0, `${star ? '' : `${from.name}.`}${pick(variables)}: s${++id};`);
    if (rarely(20)) body.push(`.${from.name} { ${read(pick(kinds) + pick(names), star ? '' : from.name)} }`);
  }
  if (rarely(4)) body.push(`.i { @import "${pick(made).name}"; p: 1 }`);
  return {'a.scss': `${[...uses, ...body].join('\n')}\n`, ...files};
}

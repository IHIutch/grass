// Functions and importers of the host, which `host.mjs` has. Some functions of
// the stylesheet call them and may not be remembered, and others may be.

export function hosted(r) {
  const {below, rarely, pick, times} = r;
  const files = {}, modules = [], parts = [];
  let id = 0;
  const file = (name, kind) => {
    const functions = [], mixins = [], spaces = [];
    let text = '@use "sass:meta";\n@use "sass:list";\n';
    // What the main file and modules load comes first.
    const loads = kind === 'part' ? [] : modules.filter(() => rarely(2));
    if (kind !== 'part') {
      if (rarely(3)) loads.push(`gen:${1 + below(3)}`);
      if (rarely(6)) loads.push(pick(['how', 'who']));
      if (rarely(80)) loads.push(pick(['broken', 'gen:0', 'nope:x']));
    }
    for (const url of loads) {
      const ns = `u${spaces.length}`, configured = url.startsWith('gen') && kind === 'main' && rarely(4);
      spaces.push([ns, url]);
      text += `@use "${url}" as ${ns}${configured ? ` with ($n: ${10 + below(9)})` : ''};\n`;
    }
    if (kind === 'module' && modules.length && rarely(4)) text += `@forward "${pick(modules)}";\n`;
    const variable = () => {
      if (spaces.length && rarely(4)) {
        const [ns, url] = pick(spaces);
        return url.startsWith('gen') ? `${ns}.$n` : /^(how|who)$/.test(url) ? `${ns}.$of` : `${ns}.$v`;
      }
      return rarely(5) ? 'if(variable-exists(sometimes), $sometimes, none)' : '$v';
    };
    const literal = () => pick([++id, `${++id}px`, `"s${++id}"`, `s${++id}`, 'red', '#abc', 'hsl(20, 30%, 40%)', '1px 2px', '(1, 2)', '[a b]',
      '(a: 1, b: 2)', 'null', 'true', '()', 'calc(1px + 2vw)', 'min(1%, 3vh)', '1.25em', 'rgba(1, 2, 3, .5)', '"a\\"b"', '(1/2)']);
    const number = local => pick([++id, `${++id}px`, 'next()', 'next()', ...(local ? ['$n', '$n'] : []), rarely(3) ? `(next() * ${1 + below(4)})` : ++id]);
    const value = (local, deep = 2) => {
      const next = () => (deep > 0 ? value(local, deep - 1) : number(local));
      const kind = below(20);
      if (kind < 4) return number(local);
      if (kind < 7 && functions.length) {
        const f = pick(functions);
        return pick([`${f}(${number(local)})`, `${f}(1)`, `${f}(2)`, `${f}($n: ${number(local)})`]);
      }
      if (kind === 7) return `host-echo(${next()})`;
      if (kind === 8) return pick([`host_pair(${next()})`, `host-pair(${next()}, ${next()})`, `host-pair($long-name: ${next()}, $a: ${next()})`]);
      if (kind === 9) return pick([`host-rest(${next()}, ${next()}, ${next()})`, `host-rest(${next()} ${next()}...)`]);
      if (kind === 10) return `host-names($a: ${next()}, $b_c: ${next()})`;
      if (kind === 11) return `host-scale(${number(local)}, ${rarely(2) ? '$by: ' : ''}${number(local)})`;
      if (kind === 12) return `host-color(${pick(['12', 'red', 'hsl(1, 20%, 30%)', 'x'])})`;
      if (kind === 13) return `host-min(${pick(['1px', '2vw', 'calc(1px + 1vw)', 'next()'])}, ${pick(['3px', '5%', 'max(1px, 2vh)'])})`;
      if (kind === 14) return `meta.keywords(host-args(${rarely(60) ? `$a: ${next()}` : next()}))`;
      if (kind === 15) return rarely(2) ? 'meta.call(meta.get-function("next"))' : `meta.call(meta.get-function("host-echo"), ${next()})`;
      if (kind === 16) return variable();
      if (kind === 17) return `if(${pick(['next() > 4', 'true', 'function-exists("next")', 'function-exists("host_pair")'])}, ${next()}, ${next()})`;
      const made = spaces.find(([, url]) => url.startsWith('gen'));
      if (kind === 18 && made) return `${made[0]}.n(${pick(['', '2', 'next()'])})`;
      return literal();
    };
    const shown = local => rarely(12) ? value(local) : rarely(4) ? `a#{${number(local)}}b` : `meta.inspect(${value(local)})`;
    const step = (local, deep) => {
      const kind = below(9);
      if (kind < 3) return `$v: ${value(local)}${rarely(2) ? ' !global' : ''};`;
      if (kind === 3) return `@if ${pick(['next() % 2 == 1', 'true', `${number(local)} == 3`])} { ${deep > 0 ? step(local, deep - 1) : '$v: 1 !global;'} }`;
      if (kind === 4) return `@each $e in ${pick(['1 2', 'host-rest(1, 2)', 'host-pair(1)'])} { ${deep > 0 ? step(local, deep - 1) : '$v: $e !global;'} }`;
      if (kind === 5) return `@warn ${value(local)};`;
      if (kind === 6) return `@if next() == 2 { $sometimes: ${value(local)} !global; }`;
      if (kind === 7) return `@for $i from 1 through ${1 + below(3)} { $v: host-echo($i) !global; }`;
      return `$w: ${value(local)};`;
    };
    const define = () => {
      const name = rarely(14) ? pick(['next', 'host-echo']) : rarely(3) && functions.length ? functions[0] : `f${functions.length}`;
      const own = !name.startsWith('f'), pure = own || rarely(4) || name === functions[0];
      const params = name === 'next' ? '($n: 0)' : `($n${rarely(3) && !pure ? `: ${number(false)}` : ''}${rarely(5) && !pure ? ', $m: next()' : ''})`;
      const steps = pure ? [] : times(below(3), () => step(true, 1));
      const result = own ? '7' : pure ? '$n * 2' : value(true);
      text += `@function ${name}${params} { ${steps.join(' ')} @return ${result}; }\n`;
      if (!functions.includes(name) && name.startsWith('f')) functions.push(name);
    };
    const inside = deep => {
      const kind = below(10);
      if (kind < 6) return `p${++id}: ${shown(false)};`;
      if (kind === 6) return step(false, 1);
      if (kind === 7 && mixins.length) return `@include ${pick(mixins)}(${number(false)});`;
      if (kind === 8 && deep > 0) return `&:n${++id} { ${inside(deep - 1)} }`;
      if (kind === 9 && parts.length) return `@import "${pick(parts)}";`;
      return `p${++id}: ${shown(false)};`;
    };
    text += `$v: ${literal()} !default;\n${rarely(3) ? '$sometimes: 0;\n' : ''}`;
    times(1 + below(3), define);
    times((kind === 'part' ? 1 : 2) + below(4), () => {
      const kind = below(9);
      if (kind === 0) return define();
      if (kind === 1) {
        const name = `m${mixins.length}`;
        text += `@mixin ${name}($n: next()) { ${times(1 + below(2), () => `q${++id}: ${shown(true)};`).join(' ')} }\n`;
        return mixins.push(name);
      }
      if (kind === 2) return text += `${step(false, 1).replace(/^\$w/, '$v')}\n`;
      if (kind === 3 && parts.length) return text += `@import "${pick(parts)}";\n`;
      text += `.r${++id} { ${times(1 + below(4), () => inside(1)).join(' ')} }\n`;
    });
    if (rarely(60)) text += `.fail { a: host-fail(${pick(['', '"why"', '1', 'next()'])}); }\n`;
    // Some files are on disk and others only an importer knows.
    const onDisk = name === 'a' || rarely(3);
    files[onDisk ? `${name}.scss` : `host:${name}`] = text;
    const url = onDisk ? (rarely(6) ? name : `alias:${name}`) : pick([name, `host:${name}`]);
    if (kind !== 'main') (kind === 'module' ? modules : parts).push(url);
  };
  times(below(3), i => file(`m${i}`, 'module'));
  times(below(3), i => file(`p${i}`, 'part'));
  file('a', 'main');
  return {'a.scss': files['a.scss'], ...files};
}

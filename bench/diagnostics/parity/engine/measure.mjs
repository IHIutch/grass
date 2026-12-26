// Measures packages with the API of `sass` with Bootstrap 5.3.9: times and memory
// of what build tools do. Run it alone:
//   lockf -k /tmp/grass-heavy.lock node measure.mjs [--memory] [PACKAGE_DIR...]
// Without folders it takes this package, `sass-embedded` and `sass`. Each part
// runs in a process of its own, one after the other. `../tools/use.mjs --times`
// has the time that Vite takes.
import {execFileSync, spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const work = fs.realpathSync(process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity'));
const scss = path.join(work, 'vite/node_modules/bootstrap/scss');
const median = all => all.toSorted((a, b) => a - b)[all.length >> 1];
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const options = {silenceDeprecations: ['import', 'global-builtin', 'color-functions', 'if-function'], quietDeps: true};
const entry = (name, more = '') => [
  `@import "bootstrap";\n.entry-${name} { @extend .btn; }\n${more}`,
  {...options, url: pathToFileURL(path.join(scss, `entry-${name}.scss`))},
];

/** The median, after three that don't count. Slow packages get fewer rounds. */
async function times(run, many = 40) {
  const all = [];
  const start = performance.now();
  for (let i = 0; i < 6 || (i < many + 3 && performance.now() - start < 3000); i++) {
    const from = performance.now();
    await run(i);
    all.push(performance.now() - from);
  }
  return median(all.slice(3));
}

/** The memory of this process and those that it started. */
function megabytes() {
  globalThis.gc();
  const run = (...args) => execFileSync(args[0], args.slice(1), {encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore']});
  const all = run('ps', '-axo', 'pid=,ppid=,rss=').trim().split('\n').map(line => line.trim().split(/\s+/).map(Number));
  const family = pid => [pid, ...all.filter(([, parent]) => parent === pid).flatMap(([child]) => family(child))];
  const sizes = family(process.pid).map(pid => {
    // `ps` also counts what macOS may take back at any time.
    const kilobytes = all.find(([one]) => one === pid)[2];
    if (process.platform !== 'darwin' || kilobytes === 0) return kilobytes / 1024;
    try {
      const [, size, unit] = /Footprint: ([\d.]+) (\w+)/.exec(run('footprint', '-p', String(pid)));
      return size * {KB: 1 / 1024, MB: 1, GB: 1024}[unit];
    } catch {
      return 0; // The `ps` from above.
    }
  });
  return sizes.reduce((a, b) => a + b).toFixed(0);
}

/** Answers from memory, as promises or not. */
function remembered(sass, promises) {
  const [found, loaded] = [new Map(), new Map()];
  const wrap = value => (promises ? Promise.resolve(value) : value);

  const ends = ['', '.scss', '/index.scss'];
  const importer = {
    canonicalize(url) {
      if (!found.has(url)) {
        const file = url.startsWith('file:') ? fileURLToPath(url) : path.join(scss, url);
        const partial = path.join(path.dirname(file), `_${path.basename(file)}`);
        const names = [partial, file].flatMap(name => ends.map(end => name + end));
        const real = names.find(name => name.endsWith('.scss') && fs.existsSync(name));
        found.set(url, real ? pathToFileURL(real) : null);
      }
      return wrap(found.get(url));
    },
    load(url) {
      if (!loaded.has(url.href)) loaded.set(url.href, {contents: fs.readFileSync(url, 'utf8'), syntax: 'scss'});
      return wrap(loaded.get(url.href));
    },
  };
  return importer;
}

const parts = {
  async 'loading with `require` and with `import`'(sass, folder) {
    // A process for each, since a program does it once.
    const {name} = JSON.parse(fs.readFileSync(path.join(folder, 'package.json'), 'utf8'));
    const load = [`require('${name}')`, `await import('${name}')`].map((code, i) => {
      const program = `const from = performance.now(); ${code}; console.log(performance.now() - from)`;
      const args = [`--input-type=${i ? 'module' : 'commonjs'}`, '-e', program];
      return median(Array.from({length: 15}, () => Number(execFileSync(process.execPath, args, {cwd: folder, encoding: 'utf8'}))));
    });
    return `${load.map(ms => ms.toFixed(1)).join(', ')} ms`;
  },
  async 'one call of a function with a number and with a list of 100'(sass) {
    const functions = {
      'number($x)': ([x]) => new sass.SassNumber(x.assertNumber().value + 1),
      'list($x)': ([x]) => x.asList.get(99),
    };
    const one = async (call, many) => {
      const run = value => {
        const source = `$x: 1; @for $i from 2 through 100 { $x: append($x, $i); }\n@for $i from 1 through ${many} { $y: ${value}; }`;
        return times(() => sass.compileString(source, {functions, silenceDeprecations: ['global-builtin']}));
      };
      return (((await run(call)) - (await run('$x'))) / many) * 1000;
    };
    return `${(await one('number($i)', 5000)).toFixed(1)}, ${(await one('list($x)', 1000)).toFixed(0)} µs`;
  },
  async 'a whole compile, `compileString`'(sass) {
    return `${(await times(() => sass.compileString(...entry('a')))).toFixed(1)} ms`;
  },
  async 'the same, `compileStringAsync`'(sass) {
    return `${(await times(() => sass.compileStringAsync(...entry('a')))).toFixed(1)} ms`;
  },
  async 'the same with an importer that answers from memory with promises'(sass) {
    const importer = remembered(sass, true);
    const [source, more] = entry('a');
    return `${(await times(() => sass.compileStringAsync(source, {...more, importer}))).toFixed(1)} ms`;
  },
  async 'one question to an importer, at once and with a promise'(sass) {
    // The questions alone: a thousand small modules.
    const importer = {canonicalize: url => new URL(url), load: () => ({contents: '', syntax: 'scss'})};
    const later = {canonicalize: async url => new URL(url), load: async () => ({contents: '', syntax: 'scss'})};
    const source = Array.from({length: 1000}, (_, i) => `@use "x:m${i}";\n`).join('');
    const sync = await times(() => sass.compileString(source, {importers: [importer]}));
    const async = await times(() => sass.compileStringAsync(source, {importers: [later]}));
    return `${(sync / 2).toFixed(1)}, ${(async / 2).toFixed(1)} µs`;
  },
  async 'eight entries, one after the other and at once'(sass) {
    const all = Array.from({length: 8}, (_, i) => entry(i));
    for (const of of all.slice(0, 3)) await sass.compileStringAsync(...of);
    const [one, together] = [[], []];
    for (let i = 0; i < 10 && (i === 0 || one[0] < 1000); i++) {
      let from = performance.now();
      for (const of of all) await sass.compileStringAsync(...of);
      one.push(performance.now() - from);
      await pause(50);
      from = performance.now();
      await Promise.all(all.map(of => sass.compileStringAsync(...of)));
      together.push(performance.now() - from);
    }
    return `${median(one).toFixed(0)}, ${median(together).toFixed(0)} ms`;
  },
  async 'an edit of a rule in the entry'(sass) {
    const compiler = await sass.initAsyncCompiler();
    return `${(await times(i => compiler.compileStringAsync(...entry('a', `.x { width: ${i}px; }\n`)))).toFixed(2)} ms`;
  },
  async 'an edit of `$spacer`, which much depends on'(sass) {
    const compiler = await sass.initAsyncCompiler();
    const [source, more] = entry('a');
    return `${(await times(i => compiler.compileStringAsync(`$spacer: ${i + 1}px;\n${source}`, more))).toFixed(1)} ms`;
  },
  async 'a stylesheet of one rule, `compileStringAsync`'(sass) {
    return `${(await times(() => sass.compileStringAsync('a { b: c; }'), 500)).toFixed(2)} ms`;
  },
  async 'memory after 1, 10 and 40 whole compiles'(sass) {
    const seen = [];
    for (let i = 1; i <= 40; i++) {
      await sass.compileStringAsync(...entry('a'));
      if ([1, 10, 40].includes(i)) seen.push(megabytes());
    }
    return `${seen.join(', ')} MB`;
  },
  async 'memory of a compiler after 1, 10 and 50 entries with an edit each, then after `dispose()`'(sass) {
    const compiler = await sass.initAsyncCompiler();
    const seen = [];
    for (let i = 1; i <= 50; i++) {
      await compiler.compileStringAsync(...entry(i));
      await compiler.compileStringAsync(...entry(i, '.x { y: z; }\n'));
      if ([1, 10, 50].includes(i)) seen.push(megabytes());
    }
    await compiler.dispose();
    await pause(2500);
    return `${seen.join(', ')}, then ${megabytes()} MB`;
  },
};

if (process.argv[2] === '--part') {
  const [name, folder] = process.argv.slice(3);
  process.stdout.write(await parts[name](createRequire(import.meta.url)(folder), folder));
  process.exit(0);
}
const only = process.argv.includes('--memory') ? 'memory' : '';
const named = process.argv.slice(2).filter(name => name !== '--memory');
const folders = named.length > 0
  ? named.map(name => path.resolve(name))
  : [fileURLToPath(new URL('../../new-engine/package', import.meta.url)), ...['sass-embedded', 'sass'].map(name => path.join(work, 'dart/node_modules', name))];
console.log(`| | ${folders.map(name => path.basename(name)).join(' | ')} |\n|---|${folders.map(() => '---:|').join('')}`);
for (const name of Object.keys(parts).filter(name => name.startsWith(only))) {
  const row = folders.map(folder => {
    const done = spawnSync(process.execPath, ['--expose-gc', fileURLToPath(import.meta.url), '--part', name, folder], {encoding: 'utf8'});
    if (done.status !== 0) throw new Error(`${name}\n${done.stderr}`);
    return done.stdout;
  });
  console.log(`| ${[name, ...row].join(' | ')} |`);
}

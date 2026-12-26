// Measures the scratch package next to `sass`: times and memory of what build
// tools do, with Bootstrap 5.3.9. Run it alone:
//   lockf -k /tmp/grass-heavy.lock node measure.mjs [PACKAGE_DIR]
// Each part runs in a process of its own, one after the other.
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const work = fs.realpathSync(process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity'));
const ours = path.resolve(process.argv[2]?.startsWith('--') ? '' : (process.argv[2] ?? path.join(work, 'package/sass')));
const theirs = path.join(work, 'dart/node_modules/sass');
const scss = path.join(work, 'vite/node_modules/bootstrap/scss');
const load = folder => createRequire(import.meta.url)(folder);
const median = all => all.toSorted((a, b) => a - b)[all.length >> 1];
const megabytes = () => (globalThis.gc?.(), process.memoryUsage.rss() / 2 ** 20);
const options = {silenceDeprecations: ['import', 'global-builtin', 'color-functions', 'if-function'], quietDeps: true};
const entry = (name, more = '') => [
  `@import "bootstrap";\n.entry-${name} { @extend .btn; }\n${more}`,
  {...options, url: pathToFileURL(path.join(scss, `entry-${name}.scss`))},
];
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));

// Dart Sass gets fewer rounds, since one takes a second.
const slow = process.argv[4]?.includes('dart');

async function times(run, many) {
  const all = [];
  const rounds = slow ? Math.min(many, 5) : many;
  for (let i = 0; i < rounds; i++) {
    const from = performance.now();
    await run(i);
    all.push(performance.now() - from);
  }
  return median(all);
}

/** Answers from memory, as promises or not. */
function remembered(sass, promises) {
  const [found, loaded] = [new Map(), new Map()];
  const wrap = value => (promises ? Promise.resolve(value) : value);
  const counts = {questions: 0};
  const ends = ['', '.scss', '/index.scss'];
  const importer = {
    canonicalize(url) {
      counts.questions++;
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
      counts.questions++;
      if (!loaded.has(url.href)) loaded.set(url.href, {contents: fs.readFileSync(url, 'utf8'), syntax: 'scss'});
      return wrap(loaded.get(url.href));
    },
  };
  return {importer, counts};
}

const parts = {
  async 'a whole compile with files from the disk, compileString'(sass) {
    return `${(await times(() => sass.compileString(...entry('a')), 40)).toFixed(1)} ms`;
  },
  async 'the same, compileStringAsync'(sass) {
    return `${(await times(() => sass.compileStringAsync(...entry('a')), 40)).toFixed(1)} ms`;
  },
  async 'with an importer that answers from memory with promises'(sass) {
    const {importer, counts} = remembered(sass, true);
    const [source, more] = entry('a');
    const time = await times(() => sass.compileStringAsync(source, {...more, importer}), 40);
    return `${time.toFixed(1)} ms, ${counts.questions / (slow ? 5 : 40)} questions`;
  },
  async 'one question to an importer'(sass) {
    // The questions alone: a thousand small modules, less those without any.
    const importer = {canonicalize: url => new URL(url), load: () => ({contents: '', syntax: 'scss'})};
    const later = {canonicalize: async url => new URL(url), load: async () => ({contents: '', syntax: 'scss'})};
    const source = Array.from({length: 1000}, (_, i) => `@use "x:m${i}";\n`).join('');
    const sync = await times(() => sass.compileString(source, {importers: [importer]}), 15);
    const async = await times(() => sass.compileStringAsync(source, {importers: [later]}), 15);
    return `${(sync / 2).toFixed(1)} µs, ${(async / 2).toFixed(1)} µs with promises`;
  },
  async 'eight entries one after the other, then at once'(sass) {
    const all = Array.from({length: 8}, (_, i) => entry(i));
    const one = await times(async () => {
      for (const [source, more] of all) await sass.compileStringAsync(source, more);
    }, slow ? 1 : 10);
        const total = [];
    for (let i = 0; i < (slow ? 1 : 10); i++) {
      await pause(50);
      total.push(await times(() => Promise.all(all.map(of => sass.compileStringAsync(...of))), 1));
    }
    return `${one.toFixed(0)} ms, ${median(total).toFixed(0)} ms`;
  },
  async 'an edit of a rule in the entry'(sass) {
    const compiler = await sass.initAsyncCompiler();
    await compiler.compileStringAsync(...entry('a'));
    return `${(await times(i => compiler.compileStringAsync(...entry('a', `.x { width: ${i}px; }\n`)), 30)).toFixed(1)} ms`;
  },
  async 'an edit of $spacer in the entry'(sass) {
    const compiler = await sass.initAsyncCompiler();
    const run = i => {
      const [source, more] = entry('a');
      return compiler.compileStringAsync(`$spacer: ${i + 1}px;\n${source}`, more);
    };
    await run(100);
    return `${(await times(run, 30)).toFixed(1)} ms`;
  },
  async 'memory after 1, 10 and 40 compiles in a row, ours also after 400'(sass) {
    const seen = [];
    for (let i = 1; i <= (slow ? 40 : 400); i++) {
      sass.compileString(...entry('a'));
      // Node.js frees nothing of an addon before this.
      await pause(0);
      if ([1, 10, 40, 400].includes(i)) seen.push(megabytes().toFixed(0));
    }
    return `${seen.join(', ')} MB`;
  },
};
// These need sessions that stay.
const kept = {
  async 'memory with 0, 1, 10 and 50 entries kept, then after dispose'(sass) {
    const compiler = await sass.initAsyncCompiler();
    const seen = [megabytes().toFixed(0)];
    for (let i = 1; i <= 50; i++) {
      await compiler.compileStringAsync(...entry(i));
      if ([1, 10, 50].includes(i)) seen.push(megabytes().toFixed(0));
    }
    await compiler.dispose();
    await pause(500);
    return `${[...seen, megabytes().toFixed(0)].join(', ')} MB`;
  },
  async 'memory of one entry after 1, 100 and 500 edits'(sass) {
    const compiler = await sass.initAsyncCompiler();
    const seen = [];
    for (let i = 1; i <= 500; i++) {
      const [source, more] = entry('a', `.x { width: ${i}px; }\n`);
      await compiler.compileStringAsync(`$spacer: ${1 + (i % 40)}px;\n${source}`, more);
      if ([1, 100, 500].includes(i)) seen.push(megabytes().toFixed(0));
    }
    return `${seen.join(', ')} MB`;
  },
};

if (process.argv[2] === '--part') {
  const [name, folder] = process.argv.slice(3);
  const sass = load(folder);
  const printed = await ({...parts, ...kept}[name])(sass);
  process.stdout.write(printed);
  process.exit(0);
}
const run = (name, folder, keep) => {
  const args = ['--expose-gc', fileURLToPath(import.meta.url), '--part', name, folder];
  const done = spawnSync(process.execPath, args, {env: {...process.env, PARITY_KEEP: keep}, encoding: 'utf8'});
  if (done.status !== 0) throw new Error(`${name}\n${done.stderr}`);
  return done.stdout;
};
const whole = [
  'a whole compile with files from the disk, compileString',
  'the same, compileStringAsync',
  'with an importer that answers from memory with promises',
  'one question to an importer',
  'eight entries one after the other, then at once',
  'memory after 1, 10 and 40 compiles in a row, ours also after 400',
];
const rows = [];
for (const name of Object.keys(parts)) {
  // Without a session to keep, every compile of ours is a whole one.
  rows.push([name, run(name, ours, whole.includes(name) ? '0' : '32'), process.argv.includes('--ours') ? '' : run(name, theirs)]);
  console.log(`| ${rows.at(-1).join(' | ')} |`);
}
for (const name of Object.keys(kept)) console.log(`| ${name} | ${run(name, ours, '1000')} | |`);

// Times a finished command, and the engine as WebAssembly, with Bootstrap 5.3.9:
//   lockf -k /tmp/grass-heavy.lock node times.mjs
// `build.sh` made both. Checks that the CSS is that of `sass`.
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {gzipSync} from 'node:zlib';

const work = fs.realpathSync(process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity'));
const entry = path.join(work, 'vite/node_modules/bootstrap/scss/bootstrap.scss');
const built = path.join(work, 'package');
const jspi = typeof WebAssembly.Suspending === 'function';
if (!jspi && !process.execArgv.length) {
  // Newer versions of Node.js have it without the flag.
  const done = spawnSync(process.execPath, ['--experimental-wasm-jspi', fileURLToPath(import.meta.url)], {stdio: 'inherit'});
  process.exit(done.status);
}
const median = all => all.toSorted((a, b) => a - b)[all.length >> 1];
const {css} = createRequire(import.meta.url)(path.join(work, 'dart/node_modules/sass')).compile(entry, {
  logger: {warn() {}, debug() {}},
});
const same = text => {
  if (text.replace(/\n$/, '') !== css) throw new Error('other CSS');
};

// ---- the command --------------------------------------------------------------
{
  const command = path.join(built, 'command');
  const time = (program, args, rounds) => {
    const all = [];
    let last;
    for (let i = 0; i < rounds; i++) {
      const from = performance.now();
      last = spawnSync(program, args, {encoding: 'utf8', maxBuffer: 1 << 30});
      all.push(performance.now() - from);
    }
    return [median(all), last];
  };
  const [none] = time(command, [], 200);
  const [ours, one] = time(command, [entry], 200);
  same(one.stdout);
  const inside = Array.from({length: 60}, () =>
    spawnSync(command, [entry, '--times'], {encoding: 'utf8', maxBuffer: 1 << 30}).stderr.match(/times (\S+) (\S+)/).slice(1).map(Number));
  const [all, files] = [0, 1].map(i => median(inside.map(of => of[i])));
  const sass = path.join(work, 'dart/node_modules');
  const native = fs.readdirSync(sass).find(name => name.startsWith('sass-embedded-') && fs.existsSync(path.join(sass, name, 'dart-sass/sass')));
  const [script] = time(process.execPath, [path.join(sass, 'sass/sass.js'), '--no-source-map', entry], 7);
  const [program] = time(path.join(sass, native, 'dart-sass/sass'), ['--no-source-map', entry], 7);
  console.log(`command: ${ours.toFixed(1)} ms, of which ${none.toFixed(1)} ms start a program that does nothing`);
  console.log(`  inside: ${all.toFixed(1)} ms, of which ${files.toFixed(1)} ms find and read files, and the rest is the engine and printing`);
  console.log(`  sass: ${script.toFixed(0)} ms; the program of sass-embedded: ${program.toFixed(0)} ms`);
}

// ---- WebAssembly ----------------------------------------------------------------
const bytes = fs.readFileSync(path.join(built, 'engine.wasm'));
console.log(`WebAssembly: ${(bytes.length / 1e6).toFixed(2)} MB, ${(gzipSync(bytes).length / 1e6).toFixed(2)} MB with gzip`);
const from = performance.now();
const compiled = await WebAssembly.compile(bytes);
console.log(`  ready after ${(performance.now() - from).toFixed(1)} ms`);
const [encoder, decoder] = [new TextEncoder(), new TextDecoder()];

/** Answers from memory: a kind and a text. */
const known = new Map();
function answer(load, url) {
  const key = `${load} ${url}`;
  if (!known.has(key)) known.set(key, look(load, url));
  return known.get(key);
}
function look(load, url) {
  const file = fileURLToPath(url);
  if (load) return [1, fs.readFileSync(file, 'utf8')];
  const partial = path.join(path.dirname(file), `_${path.basename(file)}`);
  const found = [file, `${partial}.scss`, `${file}.scss`].find(name => name.endsWith('.scss') && fs.existsSync(name));
  return found ? [1, pathToFileURL(found).href] : [0, ''];
}

function start(ask, waits) {
  let e;
  const memory = () => new Uint8Array(e.memory.buffer);
  const give = (kind, text) => {
    const content = encoder.encode(text);
    const head = kind === undefined ? 4 : 5;
    const at = e.space(content.length + head);
    new DataView(e.memory.buffer).setUint32(at, content.length + head - 4, true);
    if (head === 5) memory()[at + 4] = kind;
    memory().set(content, at + head);
    return at;
  };
  const asked = (load, at, length) => {
    const value = ask(load, decoder.decode(memory().slice(at, at + length)));
    return typeof value.then === 'function' ? value.then(v => give(...v)) : give(...value);
  };
  e = new WebAssembly.Instance(compiled, {host: {ask: waits ? new WebAssembly.Suspending(asked) : asked}}).exports;
  const take = at => {
    const length = new DataView(e.memory.buffer).getUint32(at, true);
    const text = decoder.decode(memory().slice(at + 4, at + 4 + length));
    e.free(at);
    return text;
  };
  const url = pathToFileURL(entry).href;
  if (waits) {
    const run = WebAssembly.promising(e.run);
    return {run: async () => take(await run(give(undefined, url))), size: () => e.memory.buffer.byteLength};
  }
  return {run: () => take(e.run(give(undefined, url))), size: () => e.memory.buffer.byteLength};
}

async function times(run, rounds = 60) {
  const all = [];
  for (let i = 0; i < rounds; i++) {
    const from = performance.now();
    const text = await run();
    all.push(performance.now() - from);
    same(text);
  }
  return `${median(all).toFixed(1)} ms (the first ${all[0].toFixed(0)} ms)`;
}
{
  const {run, size} = start(answer);
  console.log(`  answers at once: ${await times(run)}, ${(size() / 2 ** 20).toFixed(0)} MB of memory after 60 compiles`);
}
if (typeof WebAssembly.Suspending === 'function') {
  const {run} = start(async (...of) => answer(...of), true);
  console.log(`  promises, and the engine waits (JSPI): ${await times(run)}`);
}
{
  // An answer that is not there yet ends the compile with an error. Then it
  // starts over with all answers so far.
  let [ready, missing, runs] = [new Map(), undefined, 0];
  const {run} = start((load, url) => {
    const key = `${load} ${url}`;
    if (ready.has(key)) return ready.get(key);
    missing ??= [key, load, url];
    return [4, 'not yet'];
  });
  const again = async () => {
    ready = new Map();
    for (;;) {
      missing = undefined;
      const text = run();
      runs++;
      if (!missing) return text;
      const [key, load, url] = missing;
      const found = await answer(load, url);
      ready.set(key, found);
      // The text of what was just found will be the next question.
      if (!load && found[0]) ready.set(`1 ${found[1]}`, await answer(1, found[1]));
    }
  };
  console.log(`  promises, and it starts over for each: ${await times(again, 7)}, ${runs / 7} starts`);
}

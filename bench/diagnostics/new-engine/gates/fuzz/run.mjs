// Compares the engine with Dart Sass on random stylesheets.
// usage: run.mjs ENGINE SEED [cases per area] [area] [case number]
// SASS names the directory of the sass package. With a case number it runs
// and prints that case only. SHOW is how many problems of an area it prints. Fails if anything is wrong. A refusal is not
// wrong.
import {createHash} from 'node:crypto';
import {execSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {Worker} from 'node:worker_threads';
import {random} from './random.mjs';
import {callables} from './callables.mjs';
import {compressed} from './compressed.mjs';
import {calculations, combinators, raw} from './css.mjs';
import {extendModules, extendOneFile, extendPlaces, selectorFunctions} from './extend.mjs';
import {escapes, features, syntax} from './features.mjs';
import {functions} from './functions.mjs';
import {hosted} from './hosted.mjs';
import {imports, importsCss} from './imports.mjs';
import {alsoIndented, indented} from './indented.mjs';
import {placed} from './load.mjs';
import {maps} from './maps.mjs';
import {bigMaps, forwards} from './members.mjs';
import {mistakes} from './mistakes.mjs';
import {nest} from './nest.mjs';
import {globals, loops, scopes} from './state.mjs';
import {colors, numbers} from './values.mjs';
import {warnings} from './warnings.mjs';

const areas = {extendOneFile, extendModules, extendPlaces, nest, colors, numbers, loops, globals, scopes, placed, imports, importsCss, callables, hosted, compressed, features, syntax, escapes, warnings, maps, mistakes,
  raw, calculations, combinators, functions, selectorFunctions, indented, bigMaps, forwards};
areas.alsoIndented = alsoIndented(Object.values(areas).filter(area => area !== indented));
const [binary, seed, count = '1000', only, number] = process.argv.slice(2);
if (!seed) throw new Error('usage: run.mjs ENGINE SEED [cases per area] [area] [case number]');
const sass = process.env.SASS
  ?? execSync(`npx -y -p sass@1.101.0 -c 'dirname "$(realpath "$(which sass)")"'`, {encoding: 'utf8'}).trim();
const base = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'fuzz-')));
process.on('exit', () => fs.rmSync(base, {recursive: true, force: true}));

// The cases that were written by hand.
function fixed() {
  const text = fs.readFileSync(new URL('fixed.txt', import.meta.url), 'utf8');
  return text.split(/^=== .*\n/m).slice(1).map(part => {
    const [main, ...others] = part.split(/^--- /m);
    const files = {'a.scss': main};
    for (const other of others) files[other.slice(0, other.indexOf('\n'))] = other.slice(other.indexOf('\n') + 1);
    return files;
  });
}

// How many problems of an area to show in full.
const most = +(process.env.SHOW ?? 3);
const queue = [], tally = {}, messages = {};
function plan(area, index, files) {
  tally[area] ??= {made: 0, distinct: new Set(), valid: 0, kinds: {}, reasons: {}, wrong: []};
  queue.push({area, index, files});
}
for (const [area, make] of Object.entries(areas)) {
  if (only && only !== area) continue;
  const indexes = number ? [+number] : Array.from({length: +count}, (_, i) => i);
  for (const i of indexes) plan(area, i, make(random(seed, area, i)));
}
if (!only || only === 'fixed') {
  fixed().forEach((files, i) => { if (!number || +number === i) plan('fixed', i, files); });
}

// A worker that is replaced if Dart Sass takes too long, which some cases of
// @extend do.
class Runner {
  constructor(id) { this.id = id; }
  start() {
    const dir = path.join(base, String(this.id));
    fs.mkdirSync(dir, {recursive: true});
    this.worker = new Worker(new URL('worker.mjs', import.meta.url), {workerData: {dir, binary, sass}});
    this.worker.on('message', message => this.heard(message));
    this.worker.on('error', error => this.heard({done: true, kind: 'timeout', error}));
  }
  stop() {
    this.worker?.terminate();
    this.worker = null;
    // It may be in an endless loop, like Dart Sass.
    try { process.kill(this.engine, 'SIGKILL'); } catch { /* it has ended */ }
  }
  ask(request) {
    if (!this.worker) this.start();
    return new Promise(resolve => {
      let timer, best = request.files;
      const watch = () => {
        clearTimeout(timer);
        timer = setTimeout(() => {
          this.stop();
          resolve({kind: 'timeout', best});
        }, 500);
      };
      this.heard = message => {
        if (message.engine) this.engine = message.engine;
        if (message.smaller) best = message.smaller;
        if (!message.done) return watch();
        clearTimeout(timer);
        resolve({...message, best});
      };
      watch();
      this.worker.postMessage(request);
    });
  }
}

const show = result => result ? `${result.status} ${JSON.stringify(result.text)}` : 'nothing';
const print = files => Object.entries(files).map(([name, text]) => `-- ${name}\n${text.trim()}\n`).join('');

async function work(runner) {
  for (let next; (next = queue.pop());) {
    const {area, index, files} = next, seen = tally[area];
    const result = await runner.ask({files});
    seen.made++;
    seen.distinct.add(createHash('md5').update(JSON.stringify(files)).digest('hex'));
    if (result.valid) seen.valid++;
    if (result.kind?.startsWith('same')) {
      for (const text of result.theirs.messages) {
        const kind = text.match(/^DEPRECATION WARNING \[(.*?)\]/)?.[1] ?? text.match(/WARNING|DEBUG/)?.[0];
        messages[kind] = (messages[kind] ?? 0) + 1;
      }
    }
    seen.kinds[result.kind] = (seen.kinds[result.kind] ?? 0) + 1;
    const reasons = [result.kind === 'refused' && result.ours, !result.valid && result.theirs].filter(r => r);
    for (const {status, text} of reasons) {
      const reason = `${status}: ${text.split('\n')[0].replace(base, '').replace(/\d+/g, 'N').slice(0, 90)}`;
      seen.reasons[reason] = (seen.reasons[reason] ?? 0) + 1;
    }
    if (number) console.log(`${print(files)}Dart Sass: ${show(result.theirs)}\nengine:    ${show(result.ours)}`);
    if (!/^[A-Z]/.test(result.kind)) continue;
    let small = files, answers = result;
    const shown = seen.wrong.filter(w => w.small).map(w => w.problem);
    if (shown.length < most && !shown.includes(result.problem)) {
      small = (await runner.ask({files, smaller: true})).best;
      answers = await runner.ask({files: small});
    }
    seen.wrong.push({
      problem: result.problem, small: small !== files,
      text: `${area} ${index}: ${result.kind} (Grass: ${result.grass})\n${print(small)}`
        + (answers.other ? `Dart Sass: ${answers.other[0]}\nengine:    ${answers.other[1]}\n`
          : `Dart Sass: ${show(answers.theirs)}\nengine:    ${show(answers.ours)}\n`),
    });
  }
  runner.stop();
}

const start = Date.now();
await Promise.all([0, 1, 2, 3, 4].map(id => work(new Runner(id))));
let failed = false;
const cell = (value, width) => String(value).padStart(width);
console.log(`seed ${seed}\n${'area'.padEnd(14)}   made distinct  valid refused timeout  wrong`);
const total = {made: 0, distinct: 0, valid: 0, refused: 0, timeout: 0, wrong: 0};
const row = (area, t) => console.log(area.padEnd(14) + cell(t.made, 7) + cell(t.distinct, 9) + cell(t.valid, 7)
  + cell(t.refused, 8) + cell(t.timeout, 8) + cell(t.wrong, 7));
for (const [area, seen] of Object.entries(tally)) {
  const {made, valid, kinds, wrong} = seen;
  const numbers = {made, distinct: seen.distinct.size, valid, refused: kinds.refused ?? 0,
    timeout: kinds.timeout ?? 0, wrong: wrong.length};
  row(area, numbers);
  for (const key in total) total[key] += numbers[key];
}
row('all', total);
console.log('messages that are the same:', Object.entries(messages).map(m => m.join(' ')).join(', ') || 'none');
for (const [area, {made, valid, wrong, reasons}] of Object.entries(tally)) {
  wrong.sort((a, b) => b.small - a.small);
  for (const {text} of wrong.slice(0, most)) console.log(`\n${text}`);
  // How often each problem occurs, and one case that shows it.
  const problems = Map.groupBy(wrong, w => w.problem);
  for (const [problem, cases] of problems) console.log(`${cases.length} x ${problem} (${cases[0].text.split(':')[0]})`);
  // What the engine refuses and what Dart Sass rejects.
  if (process.env.REASONS) console.log(area, Object.entries(reasons).sort((a, b) => b[1] - a[1]).slice(0, 12));
  // A fuzzer says little if Dart Sass rejects most of what it makes, unless
  // it is about mistakes.
  const poor = !number && area !== 'mistakes' && valid * 2 <= made;
  if (poor) console.log(`${area}: only ${valid} of ${made} cases are valid`);
  failed ||= wrong.length > 0 || poor;
}
console.log(`${total.made} cases, ${total.wrong} wrong, ${((Date.now() - start) / 1000).toFixed(0)} s`);
process.exit(failed ? 1 : 0);

// Scores a package with sass-spec's tests of the JavaScript API of Sass.
//
// usage: node run.mjs PACKAGE_DIR [--file SUBSTRING] [--csv FILE] [--failures]
//
// Prints how many tests pass in each file and in each group of features.
// Every file runs in a process of its own, because one that can't load would
// end the whole run. PARITY_WORK is the folder that setup.sh made.
import {spawn} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {groupOf} from './groups.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const flag = name => {
  const at = args.indexOf(name);
  return at < 0 ? undefined : args.splice(at, 2)[1];
};
const [csv, only] = [flag('--csv'), flag('--file')];
const failures = args.includes('--failures');
const sassPackage = path.resolve(args.find(a => !a.startsWith('--')));
const work = process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity');
const pinned = fs.realpathSync(path.join(work, 'sass-spec'));
const definitions = path.join(work, 'sass');

// A copy of the suite, so that several packages can run at the same time.
// In Windows a path is only long enough for all if it starts with a short one, and
// the temporary folder can have another name than Sass gives it.
const place = process.platform === 'win32' ? path.join(work, 'js-') : path.join(os.tmpdir(), 'js-api-');
const dir = fs.realpathSync(fs.mkdtempSync(place));
process.on('exit', () => fs.rmSync(dir, {recursive: true, force: true}));
const suite = path.join(dir, 's');
fs.mkdirSync(suite);
for (const name of ['js-api-spec', 'tsconfig.json', 'package.json']) {
  fs.cpSync(path.join(pinned, name), path.join(suite, name), {recursive: true});
}
fs.symlinkSync(path.join(pinned, 'node_modules'), path.join(suite, 'node_modules'), 'junction');

// As in js-api-spec.ts, "sass" is a package that hands on the exports of the
// given one. Here it also notes which were used, and the options.
const sass = path.join(suite, 'js-api-spec/node_modules/sass');
fs.mkdirSync(sass, {recursive: true});
fs.cpSync(path.join(definitions, 'js-api-doc'), path.join(sass, 'js-api'), {recursive: true});
fs.cpSync(path.join(definitions, 'spec/deprecations.yaml'), path.join(sass, 'deprecations.yaml'));
fs.writeFileSync(path.join(sass, 'package.json'), '{"name": "sass", "types": "js-api/index.d.ts"}');
fs.writeFileSync(path.join(sass, 'index.js'), `
const real = require(${JSON.stringify(sassPackage)});
for (const key of Object.keys(real)) {
  Object.defineProperty(exports, key, {enumerable: true, configurable: true, get() {
    global.__sassUsed(key);
    return real[key];
  }});
}`);

const files = fs
  .readdirSync(path.join(suite, 'js-api-spec'), {recursive: true})
  .map(name => name.replaceAll(path.sep, '/'))
  .filter(name => name.endsWith('.test.ts') && !name.startsWith('node_modules') && name.includes(only ?? ''))
  .sort();
const results = new Map();
const queue = [...files];
// Node.js 20 can't strip types and doesn't know this.
const plain = process.features.typescript ? ['--no-experimental-strip-types'] : [];
const runNext = async () => {
  for (let file; (file = queue.shift()); ) {
    const out = path.join(dir, file.replaceAll('/', '~') + '.jsonl');
    const child = spawn(
      process.execPath,
      [...process.execArgv, ...plain, path.join(here, 'worker.cjs'), suite, sass, file, out],
      {stdio: ['ignore', 'pipe', 'pipe']},
    );
    let printed = '';
    child.stdout.on('data', data => (printed += data));
    child.stderr.on('data', data => (printed += data));
    const timer = setTimeout(() => child.kill('SIGKILL'), 180_000);
    const code = await new Promise(resolve => child.on('close', resolve));
    clearTimeout(timer);
    const lines = fs.existsSync(out) ? fs.readFileSync(out, 'utf8').split('\n').map(l => JSON.parse(l)) : [];
    const end = lines.pop() ?? {failedToLoad: `ended with ${code}: ${printed.slice(-400)}`};
    results.set(file, {tests: lines, ...end});
  }
};
await Promise.all(Array.from({length: 6}, runNext));

// Tests that Dart Sass 1.109.0 has in each file. One that doesn't load reports
// none, so its tests are missing in the groups but count in the total.
const known = JSON.parse(fs.readFileSync(path.join(here, 'tests.json'), 'utf8'));
const groups = new Map();
const rows = [];
let [passed, total] = [0, 0];
for (const file of files) {
  const {tests, failedToLoad} = results.get(file);
  // The suite itself switches some off.
  const on = tests.filter(t => t.status === 'passed' || t.status === 'failed');
  const all = Math.max(known[file] ?? 0, on.length);
  const passes = tests.filter(t => t.status === 'passed').length;
  passed += passes;
  total += all;
  console.log(`${String(passes).padStart(5)} of ${String(all).padEnd(5)} ${file}`);
  if (failedToLoad) console.log(`        does not load: ${failedToLoad.split('\n').slice(0, 3).join(' | ')}`);
  for (const t of on) {
    const group = groupOf(file, t.name);
    const of = groups.get(group) ?? groups.set(group, [0, 0]).get(group);
    of[0] += t.status === 'passed';
    of[1]++;
    rows.push([file, group, t.status, t.used.sort().join(' '), t.name]);
    if (failures && t.status === 'failed') console.log(`        FAILS ${t.name}\n              ${t.error?.split('\n')[0]}`);
  }
}
console.log(`\n${String(passed).padStart(5)} of ${total} in all, in ${groups.size} groups\n`);
for (const [name, [ok, all]] of [...groups].sort()) {
  console.log(`${String(ok).padStart(5)} of ${String(all).padEnd(5)} ${name}`);
}
if (csv) {
  const cell = text => (/[",\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text);
  fs.writeFileSync(csv, ['file,group,status,exports,test', ...rows.map(r => r.map(cell).join(','))].join('\n') + '\n');
}

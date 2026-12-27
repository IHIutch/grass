// Installs the packed package as npm does, and runs its checks with what it installed:
//   node test/installed.mjs PACKAGE.tgz [--wasm] [CHECK...]
// It needs what ../../../parity/setup.sh fetches, and works on all systems. `--wasm` takes
// the addons out first. A check that fails doesn't stop the others.
import {spawn} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const here = import.meta.dirname;
const parity = path.join(here, '../../../parity');
const work = process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity');
const sass = path.join(work, 'dart/node_modules/sass');
const isWindows = process.platform === 'win32';
const args = process.argv.slice(2);
const isWasm = args.includes('--wasm');
let [packed, ...only] = args.filter(arg => arg !== '--wasm');
packed = path.resolve(packed);

const root = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'installed-'));
process.on('exit', () => fs.rmSync(root, {recursive: true, force: true, maxRetries: 5}));

/** Runs a program, and gives its exit code and what it printed. */
function run(program, args, options) {
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, {stdio: ['ignore', 'pipe', 'pipe'], ...options});
    let printed = '';
    for (const stream of [child.stdout, child.stderr]) stream.on('data', data => (printed += data));
    child.on('error', reject);
    child.on('close', code => resolve({code, printed}));
  });
}
const node = (...args) => run(process.execPath, args);
/** On Windows `npm` and `sass` are scripts, which need a shell. */
async function script(name, args, options) {
  const {code, printed} = await run(name, args, {shell: isWindows, cwd: root, ...options});
  if (code !== 0) throw new Error(`${name} ${args.join(' ')}\n${printed}`);
  return printed;
}

async function install() {
  fs.writeFileSync(path.join(root, 'package.json'), '{"private": true}');
  await script('npm', ['install', '--no-audit', '--no-fund', '--silent', packed]);
  return path.join(root, 'node_modules/sass');
}
let ours = await install();
if (isWasm) {
  for (const name of fs.readdirSync(ours)) if (name.endsWith('.node')) fs.rmSync(path.join(ours, name));
  await script('npm', ['pack', '--silent', '--pack-destination', root], {cwd: ours});
  packed = path.join(root, path.basename(packed));
  ours = await install();
}

const engine = await run(process.execPath, ['-e', `require(${JSON.stringify(ours)})`], {env: {...process.env, SASS_SHOW_ENGINE: '1'}});
console.log(`${process.platform} ${process.arch}, Node.js ${process.version}, ${engine.printed.trim()}`);
if (engine.printed.includes('WebAssembly') !== isWasm) process.exitCode = 1;

const program = [process.execPath, path.join(ours, 'sass.js')];
const command = path.join(parity, 'cli/run.mjs');
const socket = globalThis.WebSocket ? [] : ['--experimental-websocket'];
const use = (...args) => node(...socket, path.join(parity, 'tools/use.mjs'), ...args, 'sass', packed);
const checks = {
  same: () => node(path.join(here, 'same.mjs'), sass, ours),
  edits: () => node(path.join(here, 'edits.mjs'), sass, ours),
  life: () => node(path.join(here, 'life.mjs'), '5', ours),
  // Some can't pass, such as those of the old API. Those should be the same everywhere.
  api: async () => {
    const file = path.join(root, 'api.csv');
    const {printed} = await node(path.join(parity, 'js-api/run.mjs'), ours, '--failures', '--csv', file);
    if (!fs.existsSync(file)) return {code: 1, printed};
    const failed = file => fs.readFileSync(file, 'utf8').split('\n').filter(line => line.includes(',failed,'));
    const known = new Set(failed(path.join(parity, 'js-api/results/package.csv')));
    const all = failed(file);
    const more = all.filter(line => !known.has(line));
    const isSame = more.length === 0 && all.length === known.size;
    return {code: isSame ? 0 : 1, printed: `${isSame ? '' : printed}\n${more.join('\n')}\n${all.length} tests fail, ${known.size} are known`};
  },
  // What npm makes of `bin`.
  bin: async () => {
    const printed = await script(path.join(root, 'node_modules/.bin/sass'), ['--version']);
    return {code: printed.startsWith('1.109.0') ? 0 : 1, printed};
  },
  command: async () => {
    if (!isWindows) return node(command, ...program);
    const expected = path.join(root, 'expected.json');
    await node(command, '--save', '--expected', expected, process.execPath, path.join(sass, 'sass.js'));
    return node(command, '--expected', expected, ...program);
  },
  vite: () => use(),
  'vite with functions': () => use('--functions'),
};

async function runAll(names) {
  for (const name of names) {
    if (only.length > 0 && !only.includes(name)) continue;
    const start = performance.now();
    const {code, printed} = await checks[name]().catch(error => ({code: 1, printed: String(error)}));
    const seconds = ((performance.now() - start) / 1000).toFixed(0);
    const last = printed.trim().split('\n').at(-1);
    console.log(`${code === 0 ? 'ok   ' : 'FAILS'} ${name}, ${seconds} s: ${last}`);
    if (code === 0) continue;
    process.exitCode = 1;
    console.log(printed.trim().slice(-30_000).replace(/^/gm, '    '));
  }
}
// Those with Vite take as long as all others together.
const withVite = ['vite', 'vite with functions'];
await Promise.all([runAll(Object.keys(checks).filter(name => !withVite.includes(name))), runAll(withVite)]);

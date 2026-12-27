// Uses Vite on the small project like a person would, with a compiler that npm
// installed, and says what differs: the files of a build, the answers of the
// dev server after each edit, what Vite prints and what its error page gets.
//   node use.mjs PACKAGE...     each one `sass`, `sass-embedded` or a `.tgz`
//   node use.mjs --functions PACKAGE...
//   node use.mjs --times PACKAGE...
// Each package gets a project of its own, and all run at the same time. The
// first is what the others are compared with, and `--show` prints differences.
// With `--functions`, the project calls functions of its `vite.config.js` and
// loads Bootstrap with `pkg:`.
// `--times` measures how long an edit takes until the page has its new style,
// one package after the other.
import {execFile, spawn} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {promisify} from 'node:util';
import * as project from './project.mjs';

const hasFunctions = process.argv.includes('--functions');
const {edits, start} = hasFunctions ? project.withFunctions : project;
const {vite, write} = project;
const work = fs.realpathSync(process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity'));
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const median = all => all.toSorted((a, b) => a - b)[all.length >> 1];

/** A project of someone who then changes one line in `package.json`. */
async function install(name, port) {
  const root = path.join(work, 'use', String(port));
  fs.rmSync(root, {recursive: true, force: true});
  fs.mkdirSync(root, {recursive: true});
  fs.cpSync(path.join(work, 'vite'), root, {recursive: true, verbatimSymlinks: true, mode: fs.constants.COPYFILE_FICLONE});
  const file = path.join(root, 'package.json');
  const all = JSON.parse(fs.readFileSync(file, 'utf8'));
  const [key, value] = name.endsWith('.tgz') ? ['sass', `file:${path.resolve(name)}`] : [name, '1.109.0'];
  const files = {...start, ...vite(port, false)};
  if (hasFunctions) {
    files['functions.js'] = project.withFunctions.config(key);
    const config = files['vite.config.js'].replace('scss: {', 'scss: {functions, importers, ');
    files['vite.config.js'] = `import {functions, importers} from './functions.js';\n${config}`;
  }
  write(root, files);
  fs.writeFileSync(file, JSON.stringify({...all, devDependencies: {[key]: value}}, null, 2));
  // On Windows `npm` is a script, which needs a shell.
  const npm = ['install', '--prefer-offline', '--no-audit', '--no-fund', '--silent'];
  await promisify(execFile)('npm', npm, {cwd: root, shell: process.platform === 'win32'});
  return {root, port};
}

const running = new Set();
process.on('exit', () => running.forEach(child => child.kill('SIGKILL')));
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => process.exit(1));
function run({root}, ...args) {
  const child = spawn(process.execPath, [path.join(root, 'node_modules/vite/bin/vite.js'), ...args], {
    cwd: root,
    env: {...process.env, NO_COLOR: '1'},
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const it = {child, printed: '', done: new Promise(resolve => child.on('close', resolve))};
  running.add(child);
  void it.done.then(() => running.delete(child));
  for (const stream of [child.stdout, child.stderr]) stream.on('data', data => (it.printed += data));
  return it;
}

/**
 * Without what differs from run to run: places, times, and the order of messages
 * and files. Without the stack in the code of the compiler too, and in Node.js
 * where that calls the functions.
 */
const plain = ({root, port}, text) =>
  // On Windows a path also comes in JSON, once or twice, and with other slashes.
  [root.replaceAll('\\', '\\\\\\\\'), root.replaceAll('\\', '\\\\'), root, root.replaceAll('\\', '/')]
    .reduce((text, name) => text.replaceAll(name, 'ROOT'), text)
    // A slow computer makes Vite say what took how long.
    .replace(/^\[PLUGIN_TIMINGS\][^]*#bundlertimings\s*/m, '')
    .replaceAll(`:${port}`, ':PORT')
    .replace(/\d+:\d+:\d+ [AP]M/g, 'TIME')
    .replace(/[\d.]+ ?m?s\b/g, 'TIME')
    .replace(/\bt=\d+/g, 't=0')
    .replace(/(?<=hmr update ).*/g, names => names.split(', ').sort().join(', '))
    .replace(/(?:\n|\\n|(?<=")) *at [^\n]*?(?:(?:node_modules[\\/]+sass|node:async_hooks)[^\n]*?:\d+:\d+|wasm:[^\n]*?:0x[\da-f]+|new Promise \(<anonymous>)\)?(?=\n|\\n|"|$)/g, '')
    .replace(/(\\n)+(?=")/g, '');
const messages = (project, text) =>
  [...new Set(plain(project, text).split(/\n(?=TIME )/).map(part => part.trim()))].filter(Boolean).sort().join('\n\n');

async function build(project) {
  const it = run(project, 'build');
  const status = await it.done;
  const result = {status, printed: plain(project, it.printed)};
  const dist = path.join(project.root, 'dist');
  for (const name of fs.readdirSync(dist, {recursive: true}).sort()) {
    const file = path.join(dist, name);
    if (fs.statSync(file).isFile()) result[name] = fs.readFileSync(file, 'utf8');
  }
  return result;
}

const get = ({port}, url, accept = '*/*') => {
  const ask = () => fetch(`http://127.0.0.1:${port}${url}`, {headers: {accept}});
  // On a slow computer a compile with `sass` takes longer than the server keeps a connection.
  return ask().catch(ask).then(async r => `${r.status} ${await r.text()}`);
};
const styles = [
  ['/src/main.scss', 'text/css,*/*;q=0.1'],
  ['/src/main.scss?import'],
  ['/src/App.vue?vue&type=style&index=0&scoped=true&lang.scss'],
  ['/src/App.vue?vue&type=style&index=1&scoped=true&lang.scss'],
];
/** Loads what a browser loads. */
async function page(project, loaded = styles) {
  await get(project, '/', 'text/html');
  await get(project, '/src/main.js');
  await get(project, '/src/App.vue');
  return Promise.all(loaded.map(of => get(project, ...of)));
}

/** A dev server with a page that listens like the client of Vite. */
async function serve(project) {
  const it = run(project);
  for (let i = 0; !(await get(project, '/@vite/client').catch(() => null)); i++) {
    if (i > 400) throw new Error(it.printed);
    await sleep(25);
  }
  const token = /wsToken = "([^"]+)"/.exec(await get(project, '/@vite/client'))[1];
  const socket = new WebSocket(`ws://127.0.0.1:${project.port}/?token=${token}`, 'vite-hmr');
  it.messages = [];
  it.heard = () => {};
  socket.addEventListener('message', ({data}) => {
    const message = JSON.parse(data);
    it.messages.push(message);
    it.heard(message);
  });
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve);
    socket.addEventListener('error', reject);
  });
  it.stop = async () => {
    socket.close();
    it.child.kill('SIGTERM');
    await it.done;
  };
  return it;
}

async function develop(project) {
  const it = await serve(project);
  const result = {'the first load': plain(project, (await page(project)).join('\n\n'))};
  await sleep(500);
  for (const [i, [name, files]] of edits.entries()) {
    it.messages.length = 0;
    const from = it.printed.length;
    write(project.root, files);
    // Vite tells the page after it saw the edit.
    for (let n = 0; it.messages.length === 0 && n < 60; n++) await sleep(25);
    await sleep(200);
    const answers = await page(project);
    await sleep(500);
    const step = `edit ${i + 1}, ${name}`;
    result[`${step}: answers`] = plain(project, answers.join('\n\n'));
    result[`${step}: prints`] = messages(project, it.printed.slice(from));
    const errors = it.messages.filter(({type}) => type === 'error').map(({err}) => JSON.stringify(err, null, 1));
    result[`${step}: error page`] = [...new Set(errors.map(error => plain(project, error)))].sort().join('\n\n');
  }
  await it.stop();
  return result;
}

/** From writing a file until the page has all that Vite told it to load again. */
async function wait(project) {
  // Most pages only load their styles from a script.
  const html = path.join(project.root, 'index.html');
  fs.writeFileSync(html, fs.readFileSync(html, 'utf8').replace(/<link.*?>/, ''));
  const it = await serve(project);
  await page(project, styles.slice(1));
  await sleep(1000);
  const [main, settings] = ['src/main.scss', 'src/theme/_settings.scss'].map(name => [name, start[name]]);
  const kinds = {
    'a rule in the entry': i => [main[0], main[1].replace('@extend', `width: ${i}px;\n  @extend`)],
    'a variable of all files': i => [settings[0], settings[1].replace('1.5rem', `${i}px`)],
  };
  const result = [];
  for (const [name, edit] of Object.entries(kinds)) {
    const [all, compiled] = [[], []];
    const start = performance.now();
    for (let i = 1; i <= 8 || (i <= 30 && performance.now() - start < 10_000); i++) {
      const told = new Promise(resolve => (it.heard = message => message.type === 'update' && resolve(message)));
      const [file, text] = edit(i);
      const from = performance.now();
      fs.writeFileSync(path.join(project.root, file), text);
      const {updates} = await told;
      const heard = performance.now();
      const answers = await Promise.all(
        updates.map(({type, acceptedPath, timestamp}) =>
          type === 'css-update'
            ? get(project, `${acceptedPath}?t=${timestamp}`, styles[0][1])
            : get(project, acceptedPath.includes('?') ? acceptedPath.replace('?', `?t=${timestamp}&`) : `${acceptedPath}?import&t=${timestamp}`),
        ),
      );
      const to = performance.now();
      if (!answers.some(text => text.includes(`${i}px`))) throw new Error(`An old answer\n${JSON.stringify(updates)}`);
      if (i > 3) (all.push(to - from), compiled.push(to - heard));
      await sleep(150);
    }
    result.push(`${name}: ${median(all).toFixed(0)} ms, ${median(compiled).toFixed(1)} ms of it after Vite saw the edit`);
  }
  await it.stop();
  return result;
}

const names = process.argv.slice(2).filter(name => !name.startsWith('--'));
const all = await Promise.all(names.map((name, i) => install(name, 5380 + i)));
if (process.argv.includes('--times')) {
  for (const [i, name] of names.entries()) console.log([path.basename(name), ...(await wait(all[i]))].join('\n  '));
} else {
  const results = await Promise.all(
    all.map(async project => {
      const built = Object.entries(await build(project)).map(([part, value]) => [`build: ${part}`, value]);
      return {...Object.fromEntries(built), ...(await develop(project))};
    }),
  );
  const [first] = results;
  for (const [i, result] of results.entries()) {
    const keys = [...new Set([...Object.keys(first), ...Object.keys(result)])];
    const wrong = keys.filter(key => first[key] !== result[key]);
    console.log(`${path.basename(names[i])}: ${keys.length - wrong.length} of ${keys.length} the same as with ${path.basename(names[0])}`);
    for (const key of wrong) {
      console.log(`  ${key} differs`);
      if (process.argv.includes('--show')) console.log(`--- ${first[key]}\n+++ ${result[key]}`);
    }
    if (wrong.length > 0) process.exitCode = 1;
  }
  if (process.argv.includes('--all')) console.log(first);
}
all.forEach(({root}) => fs.rmSync(root, {recursive: true, force: true}));

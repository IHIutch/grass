// Runs Vite and webpack on a small project with a recorder in place of `sass`,
// in a production build and on a dev server with edits, and writes what they
// called to $PARITY_WORK/recordings. usage: node record.mjs [NAME...]
//
// PARITY_SASS names another package than `sass` to try, and PARITY_RECORDINGS
// another folder to write to. See compare.mjs.
import {spawn} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {edits, start, write} from './project.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const work = fs.realpathSync(process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity'));
const recordings = process.env.PARITY_RECORDINGS ?? path.join(work, 'recordings');
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

const names = [
  'compile compileAsync compileString compileStringAsync initCompiler initAsyncCompiler Compiler AsyncCompiler',
  'Exception Logger NodePackageImporter Value SassArgumentList SassBoolean SassCalculation CalculationOperation',
  'CalculationInterpolation SassColor SassFunction SassMixin SassList SassMap SassNumber SassString sassNull',
  'sassTrue sassFalse Version deprecations info render renderSync types NULL TRUE FALSE',
].flatMap(line => line.split(' '));

/** Puts the recorder into a project under the name of the real package. */
function stand(project, name = 'sass') {
  const dir = path.join(project, 'node_modules', name);
  fs.rmSync(dir, {recursive: true, force: true});
  fs.mkdirSync(dir, {recursive: true});
  fs.copyFileSync(path.join(here, 'recorder.cjs'), path.join(dir, 'index.cjs'));
  fs.writeFileSync(
    path.join(dir, 'index.mjs'),
    'globalThis.__quiet = true;\n' +
      "const {default: sass} = await import('./index.cjs');\n" +
      names.map(n => `export const ${n} = sass.${n};\n`).join('') +
      'globalThis.__quiet = false;\n',
  );
  const exports = {'.': {import: './index.mjs', require: './index.cjs'}, './package.json': './package.json'};
  fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify({name, version: '1.109.0', exports}));
}

const vue = `<template><p class="one two">x</p></template>
<style lang="scss" scoped>
@use "theme/settings" as *;
.one { color: $brand; }
</style>
<style lang="scss" scoped>
@use "theme/settings" as *;
.two { margin: $gap; }
</style>
`;

/** What each tool needs next to the stylesheets. */
const tools = {
  vite: (port, maps) => ({
    'index.html':
      '<link rel="stylesheet" href="/src/main.scss"><div id="app"></div><script type="module" src="/src/main.js"></script>\n',
    'src/main.js':
      "import './main.scss';\nimport {createApp} from 'vue';\nimport App from './App.vue';\ncreateApp(App).mount('#app');\n",
    'src/App.vue': vue,
    'vite.config.js': `import vue from '@vitejs/plugin-vue';
export default {
  plugins: [vue()],
  server: {host: '127.0.0.1', port: ${port}, strictPort: true},
  css: {
    devSourcemap: ${maps},
    preprocessorOptions: {scss: {loadPaths: ['src'], quietDeps: true, silenceDeprecations: ['import']}},
  },
};
`,
  }),
  webpack: port => ({
    // Vite moves a `url()` along with its file, webpack alone doesn't.
    'src/tile.svg': start['src/theme/tile.svg'],
    'src/index.js': "import './main.scss';\nimport './main.scss?second';\n",
    'webpack.config.js': `const Extract = require('mini-css-extract-plugin');
module.exports = (env, {mode}) => ({
  mode,
  devtool: mode === 'production' ? 'source-map' : undefined,
  entry: './src/index.js',
  devServer: {host: '127.0.0.1', port: ${port}, static: false},
  module: {rules: [
    {test: /\\.svg$/, type: 'asset'},
    {test: /\\.scss$/, use: [
      mode === 'production' ? Extract.loader : 'style-loader',
      'css-loader',
      {loader: 'sass-loader', options: {sassOptions: {quietDeps: true, silenceDeprecations: ['import']}}},
    ]},
  ]},
  plugins: [new Extract()],
  stats: 'errors-only',
});
`,
  }),
};

/** Makes a project of its own for a run, so that all can run at the same time. */
function prepare(name, tool, port, packages) {
  const root = path.join(work, 'runs', name);
  fs.rmSync(root, {recursive: true, force: true});
  fs.mkdirSync(root, {recursive: true});
  // Clones on macOS, which take no space.
  fs.cpSync(path.join(work, tool, 'node_modules'), path.join(root, 'node_modules'), {
    recursive: true,
    verbatimSymlinks: true,
    mode: fs.constants.COPYFILE_FICLONE,
  });
  fs.copyFileSync(path.join(work, tool, 'package.json'), path.join(root, 'package.json'));
  packages.forEach(of => stand(root, of));
  write(root, {...start, ...tools[tool](port, name.endsWith('maps'))});
  return root;
}

const read = file =>
  fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l)) : [];
const ends = file => read(file).filter(line => line.event === 'end').length;
const mark = (file, line) => fs.appendFileSync(file, JSON.stringify(line) + '\n');

const running = new Set();
process.on('exit', () => running.forEach(child => child.kill('SIGKILL')));
process.on('SIGINT', () => process.exit(130));

/** Runs a tool of a project. Returns the process and what it prints. */
function run(root, bin, args, file, env = {}) {
  const child = spawn(process.execPath, [path.join(root, 'node_modules', bin), ...args], {
    cwd: root,
    env: {
      ...process.env,
      PARITY_SASS: process.env.PARITY_SASS ?? path.join(work, 'dart/node_modules/sass'),
      PARITY_RECORD: file,
      NO_COLOR: '1',
      ...env,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const it = {child, printed: '', done: new Promise(resolve => child.on('close', resolve))};
  running.add(child);
  child.stdout.on('data', data => (it.printed += data));
  child.stderr.on('data', data => (it.printed += data));
  void it.done.then(() => running.delete(child));
  return it;
}

async function until(what, it, file, ms = 20_000) {
  const from = Date.now();
  while (!(await what())) {
    if (Date.now() - from > ms) throw new Error(`${path.basename(file)}: waited too long\n${it.printed.slice(-2000)}`);
    await sleep(25);
  }
}

/** Waits until compiles ended and no other one starts for a while. */
async function settled(file, before, it) {
  await until(() => ends(file) > before, it, file);
  for (let last = -1; last !== ends(file); ) {
    last = ends(file);
    await sleep(400);
  }
}

const get = url => fetch(url, {headers: {accept: url.includes('direct') ? 'text/css,*/*' : '*/*'}}).then(r => r.text());

async function devVite(root, file, port) {
  const it = run(root, 'vite/bin/vite.js', [], file);
  const base = `http://127.0.0.1:${port}`;
  await until(() => get(`${base}/`).then(() => true, () => false), it, file);
  // Like a page with a <link> and a script that both load the entry.
  const page = () =>
    Promise.all(
      ['main.scss', 'main.scss?direct', 'App.vue?vue&type=style&index=0&lang.scss', 'App.vue?vue&type=style&index=1&lang.scss']
        .map(name => get(`${base}/src/${name}`)));
  mark(file, {event: 'step', name: 'the first load'});
  await get(`${base}/src/main.js`).then(() => get(`${base}/src/App.vue`));
  await page();
  await settled(file, 0, it);
  for (const [name, files] of edits) {
    const before = ends(file);
    mark(file, {event: 'step', name, files: Object.keys(files)});
    write(root, files);
    // Vite compiles when the page asks again, after it saw the edit.
    await until(async () => (await page(), ends(file) > before), it, file);
    await page();
    await settled(file, before, it);
  }
  it.child.kill('SIGTERM');
  await it.done;
}

async function devWebpack(root, file) {
  const it = run(root, 'webpack-cli/bin/cli.js', ['serve', '--mode', 'development'], file);
  mark(file, {event: 'step', name: 'the first load'});
  await settled(file, 0, it);
  for (const [name, files] of edits) {
    const before = ends(file);
    mark(file, {event: 'step', name, files: Object.keys(files)});
    write(root, files);
    await settled(file, before, it);
  }
  it.child.kill('SIGTERM');
  await it.done;
}

const build = (bin, args, env) => async (root, file) => {
  const it = run(root, bin, args, file, env);
  if ((await it.done) !== 0) fs.writeFileSync(file.replace('jsonl', 'failed.txt'), it.printed);
};
const buildVite = env => build('vite/bin/vite.js', ['build'], env);
const buildWebpack = env => build('webpack-cli/bin/cli.js', ['--mode', 'production'], env);
const both = ['sass', 'sass-embedded'];
// The tool, what to run, and the packages to replace.
const all = {
  'vite-build': ['vite', buildVite()],
  'vite-dev': ['vite', devVite],
  'vite-dev-maps': ['vite', devVite],
  'webpack-build': ['webpack', buildWebpack()],
  'webpack-dev': ['webpack', devWebpack],
  // Which package they take if there are two, and what they do with another name.
  'vite-both': ['vite', buildVite(), both],
  'webpack-both': ['webpack', buildWebpack(), both],
  'vite-info': ['vite', buildVite({PARITY_INFO: 'other-sass\t0.1.0'})],
  'webpack-info': ['webpack', buildWebpack({PARITY_INFO: 'other-sass\t0.1.0'})],
};

const wanted = process.argv.slice(2);
fs.mkdirSync(recordings, {recursive: true});
const runs = Object.entries(all).filter(([name]) => wanted.length === 0 || wanted.includes(name));
await Promise.all(
  runs.map(async ([name, [tool, record, packages = ['sass']]], i) => {
    const file = path.join(recordings, `${name}.jsonl`);
    for (const old of [file, file.replace('jsonl', 'failed.txt')]) fs.rmSync(old, {force: true});
    const port = 5390 + i;
    await record(prepare(name, tool, port, packages), file, port);
    console.log(`${name}: ${ends(file)} compiles`);
  }),
);
fs.rmSync(path.join(work, 'runs'), {recursive: true, force: true});

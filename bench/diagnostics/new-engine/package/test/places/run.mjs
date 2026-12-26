// Installs `sass` and this package in one small project each, and compares what they
// give in Node.js, in browsers and in a Cloudflare Worker on this computer:
//   node test/places/run.mjs TOOLS CORPUS PACKAGE.tgz [--times] [PLACE...]
// TOOLS is a directory where npm installed vite, wrangler and playwright. A place is
// node, workers, chromium, firefox or webkit. With `--times`, one after the other.
import {execFile, spawn} from 'node:child_process';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {promisify} from 'node:util';
import {gzipSync} from 'node:zlib';
import {projects} from './files.mjs';

const isTimed = process.argv.includes('--times');
const [tools, corpus, packed, ...named] = process.argv.slice(2).filter(name => name !== '--times').map((name, i) => (i < 3 ? path.resolve(name) : name));
const browsers = ['chromium', 'firefox', 'webkit'];
const places = named.length > 0 ? named : ['node', 'workers', ...browsers];
const here = path.dirname(fileURLToPath(import.meta.url));
const playwright = createRequire(path.join(tools, 'x.js'))('playwright');
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

const files = JSON.stringify(projects(corpus));

async function install(name, port) {
  const root = path.join(tools, 'places', name);
  fs.rmSync(root, {recursive: true, force: true});
  fs.cpSync(path.join(here, 'project'), root, {recursive: true});
  for (const file of ['cases.mjs', 'times.mjs']) fs.copyFileSync(path.join(here, file), path.join(root, file));
  fs.writeFileSync(path.join(root, 'files.json'), files);
  const dependencies = {sass: name === 'sass' ? '1.109.0' : `file:${packed}`};
  fs.writeFileSync(path.join(root, 'package.json'), JSON.stringify({private: true, type: 'module', dependencies}));
  await promisify(execFile)('npm', ['install', '--prefer-offline', '--no-audit', '--no-fund', '--silent'], {cwd: root});
  return {name, root, port};
}

/** Says how long something took. */
async function timed(what, run) {
  const start = performance.now();
  const result = await run();
  if (process.env.SHOW) console.log(`${what}: ${((performance.now() - start) / 1000).toFixed(1)} s`);
  return result;
}

const running = new Set();
process.on('exit', () => running.forEach(child => child.kill()));
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => process.exit(1));
/** Runs a tool. With a port, returns once something answers there. */
async function run({root}, tool, args, port) {
  const own = path.join(root, '.tools');
  const env = {...process.env, CI: '1', NO_COLOR: '1', WRANGLER_SEND_METRICS: 'false', XDG_CONFIG_HOME: own, WRANGLER_LOG_PATH: own};
  const child = spawn(process.execPath, [path.join(tools, 'node_modules', tool), ...args], {cwd: root, env, stdio: ['ignore', 'pipe', 'pipe']});
  running.add(child);
  let printed = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', data => (printed += data));
  const end = new Promise(resolve => child.on('close', resolve)).finally(() => running.delete(child));
  if (!port) {
    if ((await end) !== 0) throw new Error(printed);
    return;
  }
  for (let i = 0; ; i++) {
    if (child.exitCode !== null || i > 300) throw new Error(`${tool} ${args}: ${printed}`);
    if (await fetch(`http://localhost:${port}/none`).then(() => true, () => false)) break;
    await sleep(100);
  }
  return () => (child.kill(), end);
}

async function inBrowser(type, port, what) {
  const browser = await playwright[type].launch();
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(String(error)));
    await page.goto(`http://localhost:${port}/#${isTimed ? 'times' : what}`);
    const result = await page.waitForFunction(() => globalThis.result, undefined, {timeout: isTimed ? 300_000 : 100_000}).catch(e => ({jsonValue: () => ({error: `${e} ${errors}`})}));
    const text = JSON.stringify({...(await result.jsonValue()), version: browser.version()});
    return JSON.parse(text.replaceAll(/localhost:\d+/g, 'localhost'));
  } finally {
    await browser.close();
  }
}

const vite = 'vite/bin/vite.js';
/** What a project gives by place. */
async function collect(project) {
  const {name, root, port} = project;
  const isOurs = name !== 'sass';
  const chosen = isOurs ? places : places.map(place => (place === 'workers' ? 'chromium' : place));
  const all = {};
  const jobs = [];
  const add = job => jobs.push(isTimed ? job : job());
  if (chosen.includes('node') && !isTimed) {
    add(async () => (all.node = JSON.parse((await promisify(execFile)(process.execPath, ['node.js'], {cwd: root, maxBuffer: 2 ** 30})).stdout)));
  }
  if (chosen.includes('workers')) {
    add(async () => {
      const stop = await run(project, 'wrangler/bin/wrangler.js', ['dev', '--port', port, '--inspector-port', port + 1], port);
      const get = path => fetch(`http://localhost:${port}/${path}`).then(response => response.text());
      if (isTimed) {
        const {times} = await import('./times.mjs');
        all.workers = {times: {}};
        for (const entry of ['Bootstrap', 'USWDS']) all.workers.times[entry] = await times(() => get(entry), 20);
      } else {
        const text = await get(isOurs ? 'ours' : '');
        all.workers = text.startsWith('{') ? JSON.parse(text) : {error: text};
      }
      await stop();
    });
  }
  const used = browsers.filter(browser => chosen.includes(browser));
  if (used.length > 0) {
    await run(project, vite, ['build', '--logLevel', 'warn']);
    const built = fs.readdirSync(path.join(root, 'dist/assets')).filter(file => !file.startsWith('worker'));
    const size = file => gzipSync(fs.readFileSync(path.join(root, 'dist/assets', file))).length / 1e6;
    console.log(`${name}: a page loads ${built.map(file => `${file} ${size(file).toFixed(3)} MB`).join(' and ')} with gzip`);
    const stops = [];
    // `sass` in a build is what everything is compared with.
    for (const [kind, args] of Object.entries({build: ['preview'], ...(isOurs && {'dev server': []})})) {
      const own = port + 2 + stops.length;
      stops.push(await run(project, vite, [...args, '--port', own, '--strictPort'], own));
      // Browsers without JSPI still exist, but no new one is without.
      const ways = {[kind]: isOurs ? 'ours' : '', ...(isOurs && kind === 'build' && !isTimed && {'build, without JSPI': 'over'})};
      for (const type of used) {
        for (const [way, what] of Object.entries(ways)) {
          add(async () => (all[`${type}, ${way}`] = await timed(`${name} ${type} ${way}`, () => inBrowser(type, own, what))));
        }
      }
    }
    for (const job of jobs) await (isTimed ? job() : job);
    await Promise.all(stops.map(stop => stop()));
  }
  for (const job of jobs) await (isTimed ? used.length === 0 && job() : job);
  return all;
}

const installed = await Promise.all([install('sass', 5400), install('ours', 5410)]);
const results = [];
if (isTimed) for (const project of installed) results.push(await collect(project));
else results.push(...(await Promise.all(installed.map(collect))));
const [theirs, ours] = results;
if (isTimed) {
  for (const [name, all] of Object.entries({sass: theirs, ours})) for (const [place, {times, error, version, ready}] of Object.entries(all)) {
    console.log(name, place, version ?? '', ready ? `first compile on the page after ${ready.toFixed(0)} ms` : '', times ?? error);
  };
} else {
  for (const [place, mine] of Object.entries(ours)) {
    // `sass` doesn't work in Workers.
    const reference = theirs[place === 'workers' ? 'chromium, build' : place.replace(/dev server|build.*/, 'build')];
    const wrong = [mine.error, reference.error, ...(mine.wrong ?? [])].filter(Boolean);
    if (place !== 'workers' && (mine.css !== reference.css || mine.first !== reference.first)) wrong.push('what the page or the worker compiles first');
    const names = Object.keys(reference.results ?? {});
    let more = 0;
    for (const name of names) {
      if (reference.results[name] === mine.results?.[name]) continue;
      // The paths to the page and its worker are other ones there.
      if (!place.includes('build') && name.startsWith('page, ')) continue;
      // `sass` always looks for files next to a `file:` URL, even in browsers.
      if (reference.results[name].includes('only supported on Node.js') && !mine.results[name].includes('only supported')) {
        more++;
        continue;
      }
      wrong.push(name);
      if (process.env.SHOW) console.log(`${name}\n  ${reference.results[name].slice(0, 700)}\n  ${mine.results?.[name].slice(0, 700)}`);
    }
    if (names.length < 60) wrong.push(`only ${names.length} cases`);
    // The same bytes in all places.
    if (ours.node && mine.results?.USWDS !== ours.node.results.USWDS) wrong.push('not as in Node.js');
    const about = [mine.version, mine.jspi && 'JSPI'].filter(Boolean).join(', ');
    console.log(`${wrong.length > 0 ? 'WRONG' : 'ok   '} ${place}${about && ` (${about})`}: ${names.length - more} cases as with sass, ${more} only work here${wrong.map(text => `; ${text}`).join('')}`);
    if (wrong.length > 0) process.exitCode = 1;
  }
}
installed.forEach(({root}) => process.env.KEEP || fs.rmSync(root, {recursive: true, force: true}));

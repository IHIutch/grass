// Runs a program like `sass` in a prepared folder, and compares its exit code,
// what it prints and the files it writes with what Dart Sass 1.109.0 does.
//
// usage: node run.mjs [--save] [--expected FILE] [--only TEXT] [--csv FILE] PROGRAM [ARGUMENT...]
//
// --save stores the results as the expected ones. Those in expected.json are from
// macOS. On Windows many paths look different, so there `sass` has to make others.
import {spawn, spawnSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {cases, folder, watched} from './cases.mjs';

const args = process.argv.slice(2);
const flag = (name, takes) => {
  const at = args.indexOf(name);
  return at < 0 ? undefined : args.splice(at, takes ? 2 : 1)[takes ? 1 : 0];
};
const [save, only, csv, other] = [flag('--save'), flag('--only', true), flag('--csv', true), flag('--expected', true)];
const program = args.map(arg => (fs.existsSync(arg) ? path.resolve(arg) : arg));
const expectedFile = other ?? path.join(path.dirname(fileURLToPath(import.meta.url)), 'expected.json');
const isWindows = process.platform === 'win32';
const expected = fs.existsSync(expectedFile) ? JSON.parse(fs.readFileSync(expectedFile, 'utf8')) : {};
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const children = new Set();
// The whole group, because a program may only start another one.
const kill = child => {
  if (isWindows) return spawnSync('taskkill', ['/pid', String(child.pid), '/t', '/f'], {stdio: 'ignore'});
  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch {
    // It ended.
  }
};
process.on('exit', () => children.forEach(kill));
process.on('SIGINT', () => process.exit(130));

const put = (dir, files) => {
  for (const [name, text] of Object.entries(files)) {
    const file = path.join(dir, name);
    if (text === null) {
      fs.rmSync(file);
      continue;
    }
    fs.mkdirSync(path.dirname(file), {recursive: true});
    fs.writeFileSync(file, text);
  }
};

const inFolder = async (work, place = os.tmpdir()) => {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(place, 'sass-cli-')));
  put(dir, folder);
  try {
    return await work(dir);
  } finally {
    fs.rmSync(dir, {recursive: true, force: true});
  }
};

/** Without what differs in each run: the folder and the time. */
const clean = (dir, text) =>
  // On Windows a path also comes in JSON and with other slashes, and with long names
  // where the temporary folder has a short one.
  [JSON.stringify(dir).slice(1, -1), dir, dir.replaceAll(path.sep, '/')]
    .flatMap(name => [name, encodeURI(name), encodeURIComponent(name)])
    .reduce((text, name) => text.replaceAll(name, 'DIR'), text)
    .replaceAll(path.basename(dir), 'DIR')
    // Node.js 26 writes a file on a drive that doesn't exist now in one way, now in the other.
    .replaceAll('b:\\c', 'b:c')
    .replace(/^\[\d{4}-\d\d-\d\d \d\d:\d\d(:\d\d)?\] /gm, '[TIME] ');

const list = dir =>
  Object.fromEntries(
    fs
      .readdirSync(dir, {recursive: true, withFileTypes: true})
      .filter(entry => entry.isFile())
      .map(entry => path.join(entry.parentPath, entry.name))
      .sort()
      .map(file => [path.relative(dir, file), fs.readFileSync(file, 'latin1')]),
  );

/** The files that are new or have another text, or null if they are gone. */
const changes = (dir, before, after) => {
  const all = {};
  for (const name of Object.keys(after)) {
    if (after[name] !== before[name]) all[name] = clean(dir, Buffer.from(after[name], 'latin1').toString());
  }
  for (const name of Object.keys(before)) if (!(name in after)) all[name] = null;
  return all;
};

const start = (dir, args, env = {}) => {
  const child = spawn(program[0], [...program.slice(1), ...args.map(arg => arg.replace('DIR', dir))], {
    cwd: dir,
    env: {...process.env, ...env},
    detached: !isWindows,
  });
  children.add(child);
  const it = {child, stdout: '', stderr: ''};
  for (const name of ['stdout', 'stderr']) {
    child[name].setEncoding('utf8');
    child[name].on('data', data => (it[name] += data));
  }
  it.done = new Promise((resolve, reject) => {
    child.on('error', reject);
    child.on('close', code => (children.delete(child), resolve(code)));
  });
  return it;
};

const once = (dir, it, args) => async before => {
  const running = start(dir, args, it.env);
  running.child.stdin.on('error', () => {});
  if (it.close) running.child[it.close].destroy();
  running.child.stdin.end(it.stdin ?? '');
  const timer = setTimeout(() => kill(running.child), 20_000);
  const exit = await running.done;
  clearTimeout(timer);
  const said = name => {
    const text = clean(dir, running[name]);
    // Only the first line, or its first word for a version.
    return it.start ? text.split(it.about === '--version' ? ' ' : '\n')[0] : text;
  };
  return {exit, stdout: said('stdout'), stderr: said('stderr'), files: changes(dir, before, list(dir))};
};

const runCase = it =>
  inFolder(async dir => {
    put(dir, it.files ?? {});
    const first = await once(dir, it, it.args)(list(dir));
    if (!it.then) return [[it.about, first]];
    const results = [[it.about, first]];
    for (const args of it.then) {
      // Times of files count in milliseconds or in seconds.
      await sleep(1100);
      put(dir, it.touch ?? {});
      results.push([`${it.about}, again`, await once(dir, it, args)(list(dir))]);
    }
    return results;
  });

// Files are compiled in the order in which the system reports them.
const parts = text => text.split(/(?<=\n)(?=\[TIME\]|Error)/).sort();

const runWatched = it =>
  inFolder(async dir => {
    const results = [];
    let before = list(dir);
    const running = start(dir, it.args);
    // Until nothing new is printed for a while.
    const quiet = async (ms = 1500) => {
      const from = Date.now();
      const size = () => running.stdout.length + running.stderr.length;
      while (size() === 0 && Date.now() - from < 10_000) await sleep(50);
      for (let last = -1; last !== size(); ) {
        last = size();
        await sleep(ms);
      }
    };
    const take = (name, twice) => {
      const after = list(dir);
      const [stdout, stderr] = [clean(dir, running.stdout), clean(dir, running.stderr)];
      running.stdout = running.stderr = '';
      const all = text => (twice ? [...new Set(parts(text))] : parts(text)).join('');
      results.push([
        `${it.about}: ${name}`,
        {exit: running.child.exitCode, stdout: all(stdout), stderr: all(stderr), files: changes(dir, before, after)},
      ]);
      before = after;
    };
    await quiet();
    take('the start');
    for (const [name, files] of it.steps) {
      if (running.child.exitCode !== null) break;
      const both = Array.isArray(files) ? files : [files];
      for (const files of both) {
        put(dir, files);
        if (both.length > 1) await sleep(5);
      }
      before = {...before, ...Object.fromEntries(both.flatMap(f => Object.entries(f)).filter(([, text]) => text !== null))};
      for (const files of both) for (const n of Object.keys(files)) if (files[n] === null) delete before[n];
      await quiet();
      take(name, both.length > 1);
    }
    kill(running.child);
    await running.done;
    return results;
    // Dart Sass doesn't notice edits in a folder that Windows gave a short name.
  }, fs.realpathSync.native(os.tmpdir()));

const jobs = [
  ...watched.map(it => [it, () => runWatched(it)]),
  ...cases.map(it => [it, () => runCase(it)]),
].filter(([it]) => it.about.includes(only ?? ''));
const results = new Map();
const queue = [...jobs];
await Promise.all(
  Array.from({length: 8}, async () => {
    for (let job; (job = queue.shift()); ) results.set(job[0], await job[1]());
  }),
);
const all = Object.fromEntries(jobs.flatMap(([it]) => results.get(it)));

if (!only) {
  const used = new Set([...cases, ...watched].flatMap(it => it.args).map(arg => arg.replace(/=.*/, '')));
  const listed = [...all['--help'].stdout.matchAll(/^(?:-(\w), |    )--(\[no-\])?([\w-]+)/gm)];
  const flags = listed.flatMap(([, short, no, name]) => [short && `-${short}`, `--${name}`, no && `--no-${name}`]);
  const missing = flags.filter(flag => flag && !used.has(flag));
  console.log(`${flags.filter(Boolean).length} flags in --help, without a case: ${missing.join(' ') || 'none'}`);
}
if (save) {
  fs.writeFileSync(expectedFile, JSON.stringify(only ? {...expected, ...all} : all, null, 1) + '\n');
  console.log(`${Object.keys(all).length} situations saved`);
} else {
  const rows = [];
  let same = 0;
  const names = Object.keys(expected).filter(name => name in all || (!only && !(name in all)));
  for (const name of names) {
    // With `--poll` it depends on the time whether Dart Sass deletes the CSS of a file that got another name.
    if (name.endsWith('--poll: rename a file')) {
      for (const one of [all[name], expected[name]].filter(Boolean)) {
        one.stdout = one.stdout.replace(/^Deleted .*\n/gm, '');
        one.files = Object.fromEntries(Object.entries(one.files).filter(([, text]) => text !== null));
      }
    }
    // A slow system can report one change as two, and then the file is compiled twice.
    const once = text => [...new Set(parts(text))].join('');
    if (name.startsWith('--watch') && all[name] && all[name].stdout !== expected[name].stdout) {
      if (once(all[name].stdout) === expected[name].stdout) {
        console.log(`compiled twice: ${name}`);
        all[name].stdout = expected[name].stdout;
      }
    }
    const differ = ['exit', 'stdout', 'stderr', 'files'].filter(
      part => JSON.stringify(all[name]?.[part]) !== JSON.stringify(expected[name][part]),
    );
    same += differ.length === 0;
    rows.push(`"${name}",${differ.length === 0 ? 'same' : 'differs'},${differ.join(' ')}`);
    if (differ.length > 0) {
      console.log(`DIFFERS ${name}: ${differ.join(', ')}`);
      const short = value => JSON.stringify(value)?.slice(0, 300);
      differ.forEach(p => console.log(`    ${p}: ${short(all[name]?.[p])}\n    Dart Sass: ${short(expected[name][p])}`));
    }
  }
  if (csv) fs.writeFileSync(csv, `situation,result,what differs\n${rows.join('\n')}\n`);
  console.log(`${same} of ${names.length} situations the same as Dart Sass`);
  process.exitCode = same === names.length ? 0 : 1;
}

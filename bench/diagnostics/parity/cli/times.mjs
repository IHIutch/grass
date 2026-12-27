// How long the command takes for Bootstrap: to compile it to a file, and with
// `--watch` from writing an edited file until the CSS is written. After setup.sh.
//
// usage: node times.mjs [PROGRAM...]
//
// Without programs it takes `sass` and `sass-embedded` of setup.sh.
import {spawn, spawnSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const work = process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity');
const inWork = name => path.join(work, 'dart/node_modules', name);
const given = process.argv.slice(2).map(file => path.resolve(file));
const programs = given.length > 0 ? given : [inWork('sass/sass.js'), inWork('sass-embedded/dist/bin/sass.js')];
const [runs, edits] = [15, 15];

const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'sass-times-')));
process.on('exit', () => fs.rmSync(dir, {recursive: true, force: true}));
fs.mkdirSync(path.join(dir, 'src'));
fs.cpSync(path.join(work, 'vite/node_modules/bootstrap/scss'), path.join(dir, 'bootstrap'), {recursive: true});
const entry = path.join(dir, 'src/main.scss');
const text = '@import "../bootstrap/bootstrap";\n';
const median = times => times.toSorted((a, b) => a - b)[times.length >> 1].toFixed(0).padStart(6);

const compile = (program, ...args) => {
  const start = performance.now();
  const {status} = spawnSync(process.execPath, [program, '--quiet', ...args], {cwd: dir});
  if (status !== 0) throw new Error(`${program} ends with ${status}`);
  return performance.now() - start;
};

async function watch(program) {
  const output = path.join(dir, 'out/main.css');
  fs.rmSync(path.dirname(output), {recursive: true, force: true});
  // A group of its own, because a program may only start another one.
  const child = spawn(process.execPath, [program, '--quiet', '--watch', 'src:out'], {cwd: dir, detached: true});
  const times = [];
  try {
    await new Promise(resolve => child.stdout.on('data', data => String(data).includes('is watching') && resolve()));
    for (let i = 0; i < edits + 2; i++) {
      await new Promise(resolve => setTimeout(resolve, 500));
      const start = performance.now();
      fs.writeFileSync(entry, `${text}.edit { width: ${i}px; }\n`);
      while (!fs.readFileSync(output, 'utf8').includes(`width: ${i}px;\n}\n\n/*#`)) {
        if (performance.now() - start > 20_000) throw new Error(`${program} doesn't write`);
        await new Promise(resolve => setTimeout(resolve, 1));
      }
      times.push(performance.now() - start);
    }
  } finally {
    process.kill(-child.pid);
  }
  // The first edits make a session.
  return times.slice(2);
}

fs.writeFileSync(entry, text);
const [versions, wholes] = [programs.map(() => []), programs.map(() => [])];
for (let run = 0; run < runs; run++) {
  for (const [at, program] of programs.entries()) {
    versions[at].push(compile(program, '--version'));
    wholes[at].push(compile(program, 'src/main.scss', 'main.css'));
  }
}
console.log('--version, Bootstrap to a file, an edit with --watch, in ms');
for (const [at, program] of programs.entries()) {
  console.log(median(versions[at]), median(wholes[at]), median(await watch(program)), ` ${program}`);
}

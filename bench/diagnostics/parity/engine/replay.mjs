// Replays the recordings of `../tools/record.mjs` through a package: the same
// compiles, overlapping in the same way, with new importers that give the
// recorded answers, some as promises. `sass` itself first gives the answers to
// compare with, with a logger for each compile, which Vite doesn't pass.
//
//   node replay.mjs [PACKAGE_DIR] [--csv FILE] [--show] [RECORDING...]
//
// Without names it takes the recordings of Vite.
import {AsyncLocalStorage} from 'node:async_hooks';
import {fork} from 'node:child_process';
import {subscribe} from 'node:diagnostics_channel';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {edits, start, write} from '../tools/project.mjs';

const work = process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity');
const recordings = path.join(work, 'recordings');
const href = url => (url == null ? undefined : String(url));
const place = span => span && JSON.parse(JSON.stringify({...pick(span), url: href(span.url)}));
const spot = ({offset, line, column}) => ({offset, line, column});
const pick = ({start, end, text, context}) => ({start: spot(start), end: spot(end), text, context});

function load(name) {
  const lines = fs.readFileSync(path.join(recordings, `${name}.jsonl`), 'utf8').trim().split('\n').map(l => JSON.parse(l));
  const texts = new Map(lines.filter(l => l.event === 'text').map(l => [l.hash, l.contents]));
  const answers = new Map();
  for (const line of lines.filter(l => l.event === 'answer')) {
    if (!answers.has(line.id)) answers.set(line.id, new Map());
    const {at, kind, url, fromImport, containing} = line;
    const of = answers.get(line.id);
    of.set([at, kind, url, fromImport, containing].join(), line);
    // The file that asks matters only if nothing else answers.
    if (!of.has([at, kind, url].join())) of.set([at, kind, url].join(), line);
  }
  return {lines: lines.filter(l => ['step', 'start', 'end'].includes(l.event)), texts, answers};
}

// The package tells what a compile did.
const whose = new AsyncLocalStorage();
subscribe('sass:compile', ({whole, statements, ran}) => {
  Object.assign(whose.getStore() ?? {}, {whole: whole ?? (statements ? '' : 'no session'), statements, ran});
});

/** Replays a recording in the folder of its project. Returns what came out. */
async function replay(name, folder) {
  const sass = createRequire(import.meta.url)(folder);
  const {lines, texts, answers} = load(name);
  const compiler = await sass.initAsyncCompiler();
  const results = [];
  const running = new Map();
  let step = -1;

  const importer = (line, at, shape) => {
    const made = {};
    const answer = (kind, url, {fromImport, containingUrl} = {}) => {
      const of = answers.get(line.id) ?? new Map();
      let found = of.get([at, kind, url, fromImport, containingUrl === null ? null : href(containingUrl)].join());
      if (!found) {
        found = of.get([at, kind, url].join());
        results[line.id].unasked.push(`${kind} ${url}`);
      }
      const value =
        kind !== 'load'
          ? found?.found && new URL(found.found)
          : found && {
              contents: texts.get(found.text),
              syntax: found.syntax,
              sourceMapUrl: found.sourceMapUrl && new URL(found.sourceMapUrl),
            };
      return found?.promise ? new Promise(resolve => setImmediate(resolve, value)) : value;
    };
    for (const kind of Object.keys(shape)) made[kind] = (url, context) => answer(kind, String(url), context);
    return made;
  };

  for (const line of lines) {
    if (line.event === 'step') {
      step++;
      if (step > 0) write(process.cwd(), edits[step - 1][1]);
    } else if (line.event === 'end') {
      const css = results[line.id];
      await running.get(line.id);
      css.recorded = line.error ? line.error.message : line.css;
    } else {
      const options = {};
      for (const [key, value] of Object.entries(line.options)) {
        if (!['importers', 'importer', 'logger', 'url'].includes(key) && value !== 'undefined') options[key] = JSON.parse(value);
      }
      options.url = new URL(line.url);
      const shapes = JSON.parse(line.options.importers ?? '[]');
      options.importers = shapes.map((shape, at) => importer(line, at, shape));
      if (line.options.importer) options.importer = importer(line, 'own', JSON.parse(line.options.importer));
      const said = [];
      const note = kind => (message, {span, stack, deprecationType}) =>
        said.push({kind, message, span: place(span), stack, deprecation: deprecationType?.id});
      options.logger = {warn: note('warn'), debug: note('debug')};
      const result = (results[line.id] = {step: Math.max(step, 0), url: path.basename(line.url), said, unasked: []});
      const from = performance.now();
      const compile = () => compiler.compileStringAsync(texts.get(line.source), options);
      const done = whose.run(result, compile).then(
        ({css, loadedUrls, sourceMap}) => Object.assign(result, {css, loadedUrls: loadedUrls.map(href), sourceMap}),
        ({message, sassMessage, sassStack, span}) =>
          Object.assign(result, {error: {message, sassMessage, sassStack, span: place(span)}}),
      );
      running.set(line.id, done.then(() => (result.ms = performance.now() - from)));
    }
  }
  await compiler.dispose();
  return results.filter(Boolean);
}

const [mode, name, folder, out] = process.argv.slice(2);
if (mode === '--child') {
  fs.writeFileSync(out, JSON.stringify(await replay(name, folder)));
  process.exit(0);
}

// ---- the parent -------------------------------------------------------------

let [csv, show, wanted, target] = [undefined, false, [], undefined];
for (let args = process.argv.slice(2), i = 0; i < args.length; i++) {
  if (args[i] === '--csv') csv = args[++i];
  else if (args[i] === '--show') show = true;
  else if (args[i].includes('/')) target = path.resolve(args[i]);
  else wanted.push(args[i]);
}
target ??= path.join(path.dirname(fileURLToPath(import.meta.url)), '../../new-engine/package');
if (!wanted.length) wanted = ['vite-build', 'vite-dev', 'vite-dev-maps'];
const temporary = path.join(work, 'replays');
fs.mkdirSync(temporary, {recursive: true});

/** Makes the folder that the recording names, since its URLs do too. */
async function child(name, folder, out) {
  const first = load(name).lines.find(l => l.event === 'start');
  const root = fileURLToPath(first.url).split('/src/')[0];
  fs.rmSync(root, {recursive: true, force: true});
  fs.mkdirSync(path.join(root, 'node_modules'), {recursive: true});
  const tool = name.split('-')[0];
  const bootstrap = 'node_modules/bootstrap/scss';
  fs.cpSync(path.join(work, tool, bootstrap), path.join(root, bootstrap), {recursive: true});
  write(root, start);
  const run = fork(fileURLToPath(import.meta.url), ['--child', name, folder, out], {cwd: root});
  const code = await new Promise(resolve => run.on('close', resolve));
  if (code !== 0) throw new Error(`${name} ended with ${code}`);
  fs.rmSync(root, {recursive: true, force: true});
  return JSON.parse(fs.readFileSync(out));
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const rows = [];
await Promise.all(
  wanted.map(async name => {
    const known = path.join(temporary, `${name}.sass.json`);
    const age = file => fs.statSync(file).mtimeMs;
    const fresh = fs.existsSync(known) && age(known) > age(path.join(recordings, `${name}.jsonl`));
    const expected = fresh
      ? JSON.parse(fs.readFileSync(known))
      : await child(name, path.join(work, 'dart/node_modules/sass'), known);
    const got = await child(name, target, path.join(temporary, `${name}.json`));
    expected.forEach((e, i) => {
      const g = got[i];
      if ((e.css ?? e.error.message) !== e.recorded) console.log(`${name} ${i + 1}: sass itself says something else now`);
      const checks = {
        css: same(e.css, g.css),
        'loaded files': same(e.loadedUrls, g.loadedUrls),
        'source map': same(e.sourceMap, g.sourceMap),
        messages: same(e.said, g.said),
        error: same(e.error, g.error),
      };
      const wrong = Object.keys(checks).filter(key => !checks[key]);
      rows.push({
        recording: name, compile: i + 1, step: e.step, entry: e.url, result: e.error ? 'error' : 'css', messages: e.said.length,
        differs: wrong.join(' + '), unasked: g.unasked.length, whole: g.whole ?? '', statements: g.statements, ran: g.ran, ms: g.ms.toFixed(1),
      });
      if (show && wrong.length) {
        for (const key of wrong) {
          const field = {css: 'css', 'loaded files': 'loadedUrls', 'source map': 'sourceMap', messages: 'said', error: 'error'}[key];
          const [a, b] = [e, g].map(of => JSON.stringify(of[field], null, 1)?.split('\n') ?? ['(none)']);
          const at = a.findIndex((line, i) => line !== b[i]);
          console.log(`${name} ${i + 1}, ${key}: line ${at + 1} of ${a.length} and ${b.length}\n  - ${a[at]?.slice(0, 300)}\n  + ${b[at]?.slice(0, 300)}`);
        }
      }
    });
  }),
);
rows.sort((a, b) => wanted.indexOf(a.recording) - wanted.indexOf(b.recording) || a.compile - b.compile);
for (const name of wanted) {
  const of = rows.filter(row => row.recording === name);
  const wrong = of.filter(row => row.differs);
  const rebuilt = of.filter(row => row.whole === '');
  const ran = rebuilt.map(row => row.ran / row.statements).sort((a, b) => a - b);
  console.log(
    `${name}: ${of.length - wrong.length} of ${of.length} compiles the same, ${rebuilt.length} were rebuilds` +
      (ran.length ? `, which ran ${(100 * ran[ran.length >> 1]).toFixed(1)}% of the statements at the median` : '') +
      `, ${of.reduce((sum, row) => sum + Number(row.ms), 0).toFixed(0)} ms in all`,
  );
}
if (csv) {
  const keys = Object.keys(rows[0]);
  fs.writeFileSync(csv, [keys, ...rows.map(row => keys.map(key => row[key]))].map(row => row.join()).join('\n') + '\n');
}
process.exitCode = rows.some(row => row.differs) ? 1 : 0;

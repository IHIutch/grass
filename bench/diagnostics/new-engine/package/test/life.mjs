// Small programs that stop, fail or wait while threads work. Each runs in a
// process of its own with a time limit:
//   node test/life.mjs [ROUNDS] [PACKAGE]
import {spawn} from 'node:child_process';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const target = path.resolve(process.argv[3] ?? path.join(here, '..'));

// Takes more than 100 ms.
const long = '@for $i from 1 through 300000 { .a-#{$i} { width: 1px * $i; &:hover { color: red; } } }';
const setup = `
const sass = require(${JSON.stringify(target)});
const {Worker} = require('node:worker_threads');
const assert = require('node:assert/strict');
const long = ${JSON.stringify(long)};
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const memory = importers => ({importers: [{canonicalize: url => new URL('u:' + url), load: () => ({contents: 'x{y:z}', syntax: 'scss'}), ...importers}]});
const main = async run => { await run(); console.log('done'); };
`;

// What each one does, and the exit code if it isn't 0.
const programs = {
  'ends without dispose()': `main(async () => {
    const compiler = await sass.initAsyncCompiler();
    for (let i = 0; i < 3; i++) await compiler.compileStringAsync('a{b:' + i + '}');
    const other = sass.initCompiler();
    for (let i = 0; i < 3; i++) other.compileString('a{b:' + i + '}');
    await sass.compileStringAsync('a{b:c}');
  })`,
  'waits for a compile that nobody waits for': `
    sass.compileStringAsync(long).then(() => console.log('done'));`,
  'process.exit() during a compile': `
    for (let i = 0; i < 4; i++) sass.compileStringAsync(long);
    setTimeout(() => { console.log('done'); process.exit(0); }, 60 * Math.random());`,
  'process.exit() in an importer': `
    sass.compileString('@use "x"', memory({canonicalize() { console.log('done'); process.exit(0); }}));`,
  'an error of the program during a compile': [1, `
    sass.initAsyncCompiler().then(compiler => { for (let i = 0; i < 4; i++) compiler.compileStringAsync(long); });
    setTimeout(() => { console.log('done'); throw new Error("expected"); }, 60 * Math.random());`],
  'an importer that never answers': `
    sass.compileStringAsync('@use "x"', memory({load: () => new Promise(() => {})})).then(() => console.log('wrong'));
    console.log('done');`,
  'dispose() while an importer never answers': `main(async () => {
    const compiler = await sass.initAsyncCompiler();
    compiler.compileStringAsync('@use "x"', memory({load: () => new Promise(() => {})}));
    compiler.dispose().then(() => console.log('wrong'));
  })`,
  'importers that fail': `main(async () => {
    const compiler = await sass.initAsyncCompiler();
    const fail = () => { throw new Error('no'); };
    for (const importer of [{load: fail}, {canonicalize: fail}, {load: async () => fail()}, {canonicalize: async () => fail()}]) {
      for (let i = 0; i < 3; i++) {
        await assert.rejects(compiler.compileStringAsync('@use "x"', memory(importer)), /no/);
        assert.match((await compiler.compileStringAsync('@use "x"', memory({}))).css, /y: z/);
      }
    }
    await compiler.dispose();
  })`,
  'a function that never answers': `
    sass.compileStringAsync('a{b:f(1)}', {functions: {'f($a)': () => new Promise(() => {})}}).then(() => console.log('wrong'));
    console.log('done');`,
  'functions that fail': `main(async () => {
    const [compiler, now] = [await sass.initAsyncCompiler(), sass.initCompiler()];
    const fail = () => { throw new Error('no'); };
    for (const f of [fail, async () => fail(), () => 5, async () => 5, () => Promise.reject(null)]) {
      for (let i = 0; i < 3; i++) {
        await assert.rejects(compiler.compileStringAsync('a{b:f(1)}', {functions: {'f($a)': f}}), sass.Exception);
        assert.throws(() => now.compileString('a{b:f(1)}', {functions: {'f($a)': i % 2 ? fail : () => 5}}), sass.Exception);
        const same = {functions: {'f($a)': ([a]) => a}};
        assert.match((await compiler.compileStringAsync('a{b:f(1)}', same)).css, /b: 1/);
        assert.match(now.compileString('a{b:f(1)}', same).css, /b: 1/);
      }
    }
    now.dispose();
    await compiler.dispose();
  })`,
  'a function that compiles the same': `main(async () => {
    const [compiler, now] = [await sass.initAsyncCompiler(), sass.initCompiler()];
    let depth = 0;
    const text = css => new sass.SassString(css.replace(/[^0-9]/g, '') + depth, {quotes: false});
    const again = compile => ({functions: {'f($a)': ([a]) => {
      if (depth++ % 4 === 3) return a;
      const inner = compile();
      return inner instanceof Promise ? inner.then(({css}) => text(css)) : text(inner.css);
    }}});
    const later = () => compiler.compileStringAsync('a{b:f(1)}', again(later));
    const once = () => now.compileString('a{b:f(1)}', again(once));
    for (let i = 0; i < 5; i++) {
      depth = 0;
      assert.match((await later()).css, /b: 1444/);
      depth = 0;
      assert.match(once().css, /b: 1444/);
    }
    now.dispose();
    await compiler.dispose();
  })`,
  'an importer that compiles the same': `main(async () => {
    const [compiler, now] = [await sass.initAsyncCompiler(), sass.initCompiler()];
    let depth = 0;
    const again = compile => memory({load() {
      if (depth++ % 4 === 3) return {contents: 'x{y:z}', syntax: 'scss'};
      const inner = compile();
      const give = ({css}) => ({contents: css, syntax: 'css'});
      return inner instanceof Promise ? inner.then(give) : give(inner);
    }});
    const later = () => compiler.compileStringAsync('@use "x"', again(later));
    const once = () => now.compileString('@use "x"', again(once));
    for (let i = 0; i < 5; i++) {
      assert.match((await later()).css, /y: z/);
      assert.match(once().css, /y: z/);
    }
    now.dispose();
    await compiler.dispose();
  })`,
  'dispose() waits': `main(async () => {
    const compiler = await sass.initAsyncCompiler();
    let isDone = false;
    compiler.compileStringAsync(long).then(() => (isDone = true));
    await compiler.dispose();
    assert(isDone);
  })`,
  'two workers, one of them terminated': `
    const program = ${JSON.stringify('PROGRAM')}.replace('PROGRAM', () => ${JSON.stringify(`
      const {parentPort, workerData} = require('node:worker_threads');
      const sass = require(workerData.target);
      const run = async () => {
        const compiler = await sass.initAsyncCompiler();
        for (let i = 0; i < 3; i++) await compiler.compileStringAsync('a{b:' + i + '}');
        parentPort.postMessage('works');
        if (workerData.isLong) for (;;) await Promise.all([1, 2, 3].map(() => compiler.compileStringAsync(workerData.long)));
      };
      run();`)});
    main(async () => {
      const start = isLong => new Promise(resolve => {
        const worker = new Worker(program, {eval: true, workerData: {target: ${JSON.stringify(target)}, long, isLong}});
        worker.once('message', () => resolve(worker));
      });
      const [one, two] = await Promise.all([start(true), start(false)]);
      await pause(60 * Math.random());
      await one.terminate();
      assert.match(sass.compileString('a{b:c}').css, /b: c/);
      assert.match((await sass.compileStringAsync(long)).css, /a-300000/);
      await start(false);
      await two.terminate();
    })`,
  'a worker terminated while an importer waits': `
    main(async () => {
      const worker = new Worker('const {parentPort, workerData} = require("node:worker_threads");' +
        'const sass = require(workerData); const wait = () => { parentPort.postMessage("waits"); return new Promise(() => {}); };' +
        'setInterval(() => {}, 1000); sass.compileStringAsync("@use \\\\"x\\\\"", {importers: [{canonicalize: wait, load: wait}]});',
        {eval: true, workerData: ${JSON.stringify(target)}});
      await new Promise(resolve => worker.once('message', resolve));
      await worker.terminate();
      assert.match((await sass.compileStringAsync('a{b:c}')).css, /b: c/);
    })`,
  'a thousand compiles at once': `main(async () => {
    const compiler = await sass.initAsyncCompiler();
    const later = {canonicalize: async url => (await pause(1), new URL('u:' + url)), load: async url => ({contents: '.i{v:' + url.pathname + '}', syntax: 'scss'})};
    const all = Array.from({length: 1000}, (_, i) => compiler.compileStringAsync('@use "' + i + '" as _; .fn{v:' + i + '}', memory(later)));
    (await Promise.all(all)).forEach(({css}, i) => assert.equal(css, '.i {\\n  v: ' + i + ';\\n}\\n\\n.fn {\\n  v: ' + i + ';\\n}'));
    await compiler.dispose();
  })`,
  'many importers that compile something themselves': `main(async () => {
    const load = async () => ({contents: (await sass.compileStringAsync('@use "y"', memory({load: async () => (await pause(1), {contents: 'x{y:z}', syntax: 'scss'})}))).css, syntax: 'scss'});
    const all = Array.from({length: 40}, () => sass.compileStringAsync('@use "x"', memory({load})));
    (await Promise.all(all)).forEach(({css}) => assert.match(css, /y: z/));
  })`,
  // The memory grows in steps, on Linux once by 34% from 100 to 300, and then stays or
  // shrinks. With 150 KB more for each compiler it grows by 50 to 75% here.
  '900 compilers': `main(async () => {
    const text = '@for $i from 1 through 1000 { .a-#{$i} { width: 1px * $i; } }';
    let after100;
    for (let i = 1; i <= 900; i++) {
      const [compiler, now] = [await sass.initAsyncCompiler(), sass.initCompiler()];
      for (let j = 0; j < 3; j++) await compiler.compileStringAsync(text + '.b{c:' + j + '}');
      for (let j = 0; j < 3; j++) now.compileString(text + '.b{c:' + j + '}');
      await compiler.dispose();
      now.dispose();
      if (i === 100) after100 = (gc(), process.memoryUsage.rss());
    }
    gc();
    const more = process.memoryUsage.rss() / after100 - 1;
    assert(more < 0.5, 'takes ' + Math.round(more * 100) + '% more');
  })`,
};

function run(name) {
  const [code, program] = [programs[name]].flat().length === 2 ? programs[name] : [0, programs[name]];
  return new Promise(resolve => {
    const child = spawn(process.execPath, ['--expose-gc', '-e', setup + program], {stdio: ['ignore', 'pipe', 'pipe']});
    let printed = '';
    child.stdout.on('data', data => (printed += data));
    child.stderr.on('data', data => (printed += data));
    const timer = setTimeout(() => child.kill('SIGKILL'), 120_000);
    child.on('close', (got, signal) => {
      clearTimeout(timer);
      const isRight = got === code && printed.startsWith('done\n') && (code !== 0 || printed === 'done\n');
      resolve(isRight ? undefined : `${name}: ${signal ?? got}\n${printed.slice(0, 1500)}`);
    });
  });
}

const rounds = Number(process.argv[2] ?? 1);
const queue = Array.from({length: rounds}, () => Object.keys(programs)).flat();
let [right, wrong] = [0, 0];
await Promise.all(
  Array.from({length: 4}, async () => {
    while (queue.length > 0) {
      const problem = await run(queue.shift());
      if (problem) console.log(`## ${problem}`), wrong++;
      else right++;
    }
  }),
);
console.log(`${right} right, ${wrong} wrong`);
process.exitCode = wrong > 0 ? 1 : 0;

// Compiles cases with Dart Sass and with the engine, and compares them.
import {spawn} from 'node:child_process';
import {createRequire} from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import {parentPort, workerData} from 'node:worker_threads';

const {dir, binary} = workerData;
const sass = createRequire(import.meta.url)(workerData.sass);

// One running `compare serve`, started again if it hangs.
let engine = null;
function start() {
  const child = spawn(binary, ['serve'], {stdio: ['pipe', 'pipe', 'inherit']});
  parentPort.postMessage({engine: child.pid});
  let data = Buffer.alloc(0), waiting = null;
  child.stdout.on('data', more => {
    data = Buffer.concat([data, more]);
    const end = data.indexOf(10);
    if (end < 0) return;
    const [status, length] = data.subarray(0, end).toString().split(' ');
    if (data.length < end + 1 + +length) return;
    const text = data.subarray(end + 1, end + 1 + +length).toString();
    data = Buffer.alloc(0);
    waiting({status, text});
  });
  return {child, ask: request => new Promise(resolve => { waiting = resolve; child.stdin.write(request); })};
}

async function run(which, files) {
  engine ??= start();
  const parts = [`${which} ${Object.keys(files).length}\n`];
  for (const [name, text] of Object.entries(files)) {
    parts.push(`${path.join(dir, name)} ${Buffer.byteLength(text)}\n${text}`);
  }
  let timer;
  const late = new Promise(resolve => { timer = setTimeout(resolve, 1000, {status: 'hangs', text: ''}); });
  const result = await Promise.race([engine.ask(parts.join('')), late]);
  clearTimeout(timer);
  if (result.status === 'hangs') {
    engine.child.kill('SIGKILL');
    engine = null;
  }
  return result;
}

function dart(files) {
  for (const name of fs.readdirSync(dir)) fs.rmSync(path.join(dir, name));
  for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(dir, name), text);
  try {
    const {css} = sass.compile(path.join(dir, 'a.scss'),
      {logger: sass.Logger.silent, alertAscii: true, alertColor: false});
    return {status: 'css', text: css && css + '\n'};
  } catch (error) {
    return {status: 'error', text: `Error: ${error.message}`};
  }
}

// Paths without their directory, which the two show in different ways. Dart
// Sass draws a snippet inside a message with Unicode even in ASCII.
const glyphs = {'╷': ',', '│': '|', '╵': "'"};
const plain = text => text.replace(/[^\s"(]*\/([^\/\s]+\.s?css)/g, '$1').replace(/[╷│╵]/g, c => glyphs[c])
  .replace(/^(  \S+ \d+:\d+) +/gm, '$1  ').trim();

// Capitals mean that something is wrong.
function judge(ours, theirs) {
  if (ours.status === 'refused') return 'refused';
  if (ours.status === 'panic') return 'PANIC';
  if (ours.status === 'hangs') return 'HANGS';
  if (ours.status === 'css' && theirs.status === 'css') return ours.text === theirs.text ? 'same' : 'DIFFERENT CSS';
  if (ours.status === 'css') return 'ACCEPTS';
  if (theirs.status === 'css') return 'REJECTS';
  return plain(ours.text) === plain(theirs.text) ? 'same error' : 'OTHER ERROR';
}

// What is wrong with a case, so that a smaller one can show the same.
function problem(ours, theirs) {
  const kind = judge(ours, theirs);
  if (kind !== 'OTHER ERROR') return kind;
  const place = text => text.match(/\S+ \d+:\d+ /)?.[0];
  const [a, b] = [plain(theirs.text), plain(ours.text)].map(t => t.replace(/line \d+, column \d+ of \S+/, 'line N'));
  return a.split('\n')[0] === b.split('\n')[0]
    ? `${kind}, ${place(a) === place(b) ? 'same place' : 'another place'}: ${a.split('\n')[0]}`
    : `${kind}: ${a.split('\n')[0]} | ${b.split('\n')[0]}`;
}

const problemOf = async files => {
  const theirs = dart(files);
  return problem(await run('new', files), theirs);
};

// Everything that can be taken out of a stylesheet: blocks, their braces, and
// a few tokens in a row.
function* smaller(text) {
  const tokens = text.split(/(\/\*[^]*?\*\/|\/\/.*\n|[{}();,]|\s+)/).filter(t => t);
  const without = (from, to) => tokens.slice(0, from).concat(tokens.slice(to)).join('');
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i] !== '{') continue;
    let depth = 0, end = i, begin = i;
    for (; end < tokens.length; end++) {
      if (tokens[end] === '{') depth++;
      if (tokens[end] === '}' && --depth === 0) break;
    }
    while (begin > 0 && !/^[{};]$|^\/[*/]/.test(tokens[begin - 1])) begin--;
    yield without(begin, end + 1);
    yield [...tokens.slice(0, begin), ...tokens.slice(i + 1, end), ...tokens.slice(end + 1)].join('');
  }
  for (let n = 8; n >= 1; n--) for (let i = 0; i + n <= tokens.length; i++) yield without(i, i + n);
}

async function shrink(files) {
  const until = Date.now() + 8000, first = await problemOf(files);
  for (let again = true; again;) {
    again = false;
    for (const name of Object.keys(files)) {
      for (const text of smaller(files[name])) {
        if (Date.now() > until) return;
        const candidate = {...files, [name]: text};
        parentPort.postMessage({busy: true});
        if (await problemOf(candidate) !== first) continue;
        files = candidate;
        parentPort.postMessage({smaller: files});
        again = true;
        break;
      }
    }
  }
}

parentPort.on('message', async ({files, smaller}) => {
  if (smaller) {
    await shrink(files);
    return parentPort.postMessage({done: true});
  }
  const theirs = dart(files), ours = await run('new', files), kind = judge(ours, theirs);
  const grass = /^[A-Z]/.test(kind) ? judge(await run('grass', files), theirs) : undefined;
  parentPort.postMessage({done: true, kind, problem: problem(ours, theirs), valid: theirs.status === 'css', ours, theirs, grass});
});

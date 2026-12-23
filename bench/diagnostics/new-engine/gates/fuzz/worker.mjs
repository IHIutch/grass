// Compiles cases with Dart Sass and with the engine, and compares them.
import {spawn} from 'node:child_process';
import {createRequire} from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {parentPort, workerData} from 'node:worker_threads';
import {host} from './host.mjs';
import {difference, read} from './map.mjs';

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

async function run(which, files, mode = 'quiet') {
  engine ??= start();
  const parts = [`${which} ${mode} ${Object.keys(files).length}\n`];
  for (const [name, text] of Object.entries(files)) {
    parts.push(`${path.join(dir, name)} ${Buffer.byteLength(text)}\n${text}`);
  }
  let timer;
  const late = new Promise(resolve => { timer = setTimeout(resolve, 250, {status: 'hangs', text: ''}); });
  const result = await Promise.race([engine.ask(parts.join('')), late]);
  clearTimeout(timer);
  if (result.status === 'hangs') {
    engine.child.kill('SIGKILL');
    engine = null;
  }
  const messages = result.status === 'refused' ? [] : result.text.split('\0');
  const text = messages.pop() ?? result.text;
  const map = mode === 'all' && result.status === 'css' ? read(messages.pop()) : undefined;
  return {status: result.status, text, messages, map};
}

function dart(files) {
  for (const name of fs.readdirSync(dir)) fs.rmSync(path.join(dir, name));
  for (const [name, text] of Object.entries(files)) if (!name.includes(':')) fs.writeFileSync(path.join(dir, name), text);
  // Without a logger it prints each message as its command line does.
  const print = process.stderr.write, messages = [];
  process.stderr.write = text => messages.push(text.slice(0, -1));
  try {
    const {css, sourceMap: {sources, mappings}} = sass.compile(path.join(dir, Object.keys(files)[0]),
      {alertAscii: true, alertColor: false, verbose: true, sourceMap: true,
        style: 'style:compressed' in files ? 'compressed' : 'expanded', ...host(sass, workerData.sass, files, dir)});
    return {status: 'css', text: css && css + '\n', messages, map: [sources.map(url => url.startsWith('file:') ? fileURLToPath(url) : url), mappings]};
  } catch (error) {
    return {status: 'error', text: `Error: ${error.message}`, messages};
  } finally {
    process.stderr.write = print;
  }
}

// Paths without their directory, which the two show in different ways. Dart
// Sass draws a snippet inside a message with Unicode even in ASCII. The last
// digits of sines and the like depend on the JavaScript engine.
const glyphs = {'╷': ',', '│': '|', '╵': "'", '┌': '+', '└': '+', '─': '-'};
const plain = text => text.replace(/[^\s"(]*\/([^\/\s]+\.(?:s[ac]ss|css))/g, '$1').replace(/[╷│╵┌└─]/g, c => glyphs[c])
  .replace(/\d+\.\d{11,}/g, n => (+n).toPrecision(13)).replace(/^( *\d* *\| )[,'/\\](?=[ -])/gm, '$1+').replace(/^((?:  )?  \S+ \d+:\d+) +/gm, '$1  ').trim();

// Written in JavaScript, Dart Sass rounds the digits of large integers.
const rounded = css => css.replace(/\d{17,}/g, digits => String(+digits));

// The first message that only one of them has, or has there.
function otherMessage(ours, theirs) {
  const [a, b] = [theirs, ours].map(answer => answer.messages.map(plain));
  const at = a.findIndex((text, i) => text !== b[i]);
  return at < 0 && a.length === b.length ? null : at < 0 ? [undefined, b[a.length]] : [a[at], b[at]];
}

// Errors as they are compared. If several members clash, either may be named.
// One error of Dart Sass is about a bug of its own, which hides its place.
function sameError(ours, theirs) {
  const text = error => plain(error.text).replace(/( both define a \w+ named )\S+/, '$1');
  if (theirs.text.includes('BUG: This should include a source span')) return text(ours).split('\n')[0] === text(theirs).split('\n')[0];
  return text(ours) === text(theirs);
}

// Capitals mean that something is wrong.
function judge(ours, theirs, messages = true) {
  if (ours.status === 'refused') return 'refused';
  if (ours.status === 'panic') return 'PANIC';
  if (ours.status === 'hangs') return 'HANGS';
  if (/^Error: (Bad state|Maximum call stack)/.test(theirs.text)) return 'crash of Dart Sass';
  if (ours.status !== theirs.status) return ours.status === 'css' ? 'ACCEPTS' : 'REJECTS';
  const css = ours.status === 'css';
  if (!(css ? rounded(ours.text) === rounded(theirs.text) : sameError(ours, theirs))) return css ? 'DIFFERENT CSS' : 'OTHER ERROR';
  if (messages && otherMessage(ours, theirs)) return 'OTHER WARNINGS';
  if (messages && css && difference(ours.map, theirs.map)) return 'OTHER MAP';
  return css ? 'same' : 'same error';
}

// What is wrong with a case, so that a smaller one can show the same.
function problem(ours, theirs) {
  const kind = judge(ours, theirs);
  if (kind === 'OTHER WARNINGS') {
    // Numbers and names change when the case gets smaller.
    const [a, b] = otherMessage(ours, theirs).map(text => text?.split('\n')[0].replace(/^(\S+?:)\d+/, '$1'));
    return `${kind}: ${a} | ${b === a ? 'the same elsewhere or in other words' : b}`;
  }
  if (kind !== 'OTHER ERROR') return kind;
  const place = text => text.match(/\S+ \d+:\d+ /)?.[0];
  const [a, b] = [plain(theirs.text), plain(ours.text)].map(t => t.replace(/line \d+, column \d+ of \S+/, 'line N'));
  return a.split('\n')[0] === b.split('\n')[0]
    ? `${kind}, ${place(a) === place(b) ? 'same place' : 'another place'}: ${a.split('\n')[0]}`
    : `${kind}: ${a.split('\n')[0]} | ${b.split('\n')[0]}`;
}

const problemOf = async files => {
  const theirs = dart(files);
  return problem(await run('new', files, 'all'), theirs);
};

// Everything that can be taken out of a stylesheet: blocks, their braces, and
// a few tokens in a row. In the indented syntax, whole lines first.
function* smaller(text, indented) {
  if (indented) {
    const lines = text.split('\n');
    for (let n = 6; n >= 1; n--) for (let i = 0; i + n <= lines.length; i++) yield lines.toSpliced(i, n).join('\n');
  }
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
      for (const text of smaller(files[name], name.endsWith('.sass'))) {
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
  const theirs = dart(files), ours = await run('new', files, 'all'), kind = judge(ours, theirs);
  const grass = /^[A-Z]/.test(kind) ? judge(await run('grass', files), theirs, false) : undefined;
  parentPort.postMessage({done: true, kind, problem: problem(ours, theirs), valid: theirs.status === 'css', ours, theirs, grass,
    other: kind === 'OTHER WARNINGS' ? otherMessage(ours, theirs) : kind === 'OTHER MAP' ? difference(ours.map, theirs.map) : undefined});
});

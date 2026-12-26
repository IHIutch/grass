// Says what the recordings of record.mjs show that each tool uses, as
// results/tools.csv. usage: node summarize.mjs
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const work = process.env.PARITY_WORK ?? path.join(os.homedir(), '.cache/grass-parity');
const recordings = path.join(work, 'recordings');
const rows = [];
for (const file of fs.readdirSync(recordings).filter(name => name.endsWith('.jsonl')).sort()) {
  const run = file.replace('.jsonl', '');
  const lines = fs.readFileSync(path.join(recordings, file), 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l));
  const uses = new Map();
  const use = (kind, what, value = '') => {
    // No path of the machine it ran on.
    const shown = value.replace(/"(file:\/\/)?\/[^"]*\/(src|node_modules)\//g, '"$1/$2/');
    const key = `${kind},${what}`;
    const of = uses.get(key) ?? uses.set(key, {times: 0, values: new Set()}).get(key);
    of.times++;
    if (shown && of.values.size < 3) of.values.add(shown);
  };
  const open = new Map();
  for (const line of lines) {
    if (line.event === 'load') use('package', line.package);
    if (line.event === 'compiler') use('export', 'initAsyncCompiler');
    if (line.event === 'dispose') use('compiler', 'dispose', line.running > 0 ? 'while compiles run' : '');
    if (line.event === 'read' && line.key !== 'then') use(line.kind, line.key);
    if (line.event === 'start') {
      use(line.compiler ? 'compiler' : 'export', line.call);
      for (const [key, value] of Object.entries(line.options)) use('option', key, value);
      const twin = [...open.values()].filter(other => other.url === line.url);
      if (twin.some(other => other.source === line.source)) use('at the same time', 'the same URL and source');
      if (twin.some(other => other.source !== line.source)) use('at the same time', 'the same URL and another source');
      if (open.size > twin.length) use('at the same time', 'another URL');
      open.set(line.id, line);
    }
    if (line.event === 'end') open.delete(line.id);
    if (line.event === 'answer') {
      use('importer', line.kind, line.promise ? 'a promise' : 'no promise');
      if (line.containing) use('importer', 'containingUrl');
    }
    if (line.event === 'message') use('message', line.kind, line.deprecation || '');
  }
  for (const [key, {times, values}] of uses) {
    const text = [...values].join(' | ');
    rows.push(`${run},${key},${times},${/[",]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text}`);
  }
}
const out = path.join(path.dirname(fileURLToPath(import.meta.url)), 'results/tools.csv');
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, `run,kind,what,times,values\n${rows.join('\n')}\n`);
console.log(rows.join('\n'));

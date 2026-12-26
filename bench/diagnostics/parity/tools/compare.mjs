// Says whether two folders of recordings have the same results: after each
// edit the same CSS or error for each entry. How often a tool compiles depends
// on timing, so that is not compared.
// usage: node compare.mjs DIR DIR
import fs from 'node:fs';
import path from 'node:path';

const results = file => {
  const [found, urls, count] = [new Map(), new Map(), {compiles: 0}];
  let step = 0;
  for (const line of fs.readFileSync(file, 'utf8').trim().split('\n').map(l => JSON.parse(l))) {
    if (line.event === 'step') step++;
    if (line.event === 'start') urls.set(line.id, `${path.basename(line.url)} ${line.source}`);
    if (line.event !== 'end') continue;
    count.compiles++;
    const key = `edit ${step - 1}, ${urls.get(line.id)}`;
    const {css, sourceMap, loadedUrls, error} = line;
    if (!found.has(key)) found.set(key, new Set());
    found.get(key).add(JSON.stringify([css, sourceMap, loadedUrls, error]));
  }
  return {found, ...count};
};
const [a, b] = process.argv.slice(2);
for (const file of fs.readdirSync(b).filter(name => name.endsWith('.jsonl')).sort()) {
  const [one, other] = [a, b].map(dir => results(path.join(dir, file)));
  const keys = [...new Set([...one.found.keys(), ...other.found.keys()])];
  const text = (of, key) => [...(of.found.get(key) ?? [])].sort().join();
  const wrong = keys.filter(key => text(one, key) !== text(other, key));
  wrong.forEach(key => console.log(`${file}: ${key} differs`));
  console.log(`${file}: ${keys.length - wrong.length} of ${keys.length} results the same (${one.compiles} and ${other.compiles} compiles)`);
  if (wrong.length) process.exitCode = 1;
}

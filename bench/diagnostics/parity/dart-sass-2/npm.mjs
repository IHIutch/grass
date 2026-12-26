// Which versions of Sass are installed, and which versions the tools accept.
// usage: node npm.mjs   (asks only registry.npmjs.org and api.npmjs.org)
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const json = url => fetch(url).then(r => (r.ok ? r.json() : Promise.reject(new Error(`${url}: ${r.status}`))));
const group = version => {
  const [major, minor] = version.split('.').map(part => parseInt(part));
  if (major >= 2) return '2.x';
  if (minor >= 109) return '1.109';
  if (minor >= 102) return '1.102 to 1.108';
  if (minor >= 98) return '1.98 to 1.101';
  if (minor >= 80) return '1.80 to 1.97';
  return 'before 1.80';
};
const rows = [];
for (const name of ['sass', 'sass-embedded']) {
  const {downloads} = await json(`https://api.npmjs.org/versions/${name}/last-week`);
  const all = Object.values(downloads).reduce((a, b) => a + b, 0);
  const groups = {};
  for (const [version, count] of Object.entries(downloads)) groups[group(version)] = (groups[group(version)] ?? 0) + count;
  for (const [of, count] of Object.entries(groups).sort()) {
    rows.push(['downloads of a week', name, of, `${((count / all) * 100).toFixed(1)}%`]);
  }
}
const tools = [
  ['vite'], ['vite', 'beta'], ['sass-loader'], ['next'], ['next', 'canary'], ['@angular/build'], ['@angular/build', 'next'],
  ['@parcel/transformer-sass'], ['esbuild-sass-plugin'], ['gatsby-plugin-sass'],
];
for (const [name, tag = 'latest'] of tools) {
  const about = await json(`https://registry.npmjs.org/${name.replace('/', '%2f')}/${tag}`);
  const range = about.peerDependencies?.sass ?? about.dependencies?.sass ?? 'none';
  const kind = about.peerDependencies?.sass ? 'peer' : about.dependencies?.sass ? 'its own' : '';
  rows.push([`accepted versions (${kind})`, name, about.version, range]);
}
const out = path.join(path.dirname(fileURLToPath(import.meta.url)), 'results/npm.csv');
fs.writeFileSync(out, `what,package,version,value\n${rows.map(r => r.map(c => (/,/.test(c) ? `"${c}"` : c)).join(',')).join('\n')}\n`);
console.log(rows.map(r => r.join('  ')).join('\n'));

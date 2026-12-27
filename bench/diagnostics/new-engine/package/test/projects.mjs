// Compiles the fifteen projects with `compile()` and `loadPaths`, with Dart Sass
// and with this package, and compares all of the result and what they print:
//   node test/projects.mjs DIRECTORY_OF_SASS CORPUS [PACKAGE]
// `../../gates/corpus.sh` fetches the projects.
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {createRequire} from 'node:module';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = name => fileURLToPath(new URL(name, import.meta.url));

function one([directory, entry, load]) {
  const sass = createRequire(import.meta.url)(directory);
  // Two of them have no entry that is Sass as it is.
  const own = here(`../../gates/entries/${path.basename(process.cwd())}.scss`);
  const all = {};
  for (const style of ['expanded', 'compressed']) {
    const options = {loadPaths: [load], sourceMap: true, sourceMapIncludeSources: true, style};
    all[style] = fs.existsSync(own)
      ? sass.compileString(fs.readFileSync(own, 'utf8'), {...options, url: pathToFileURL(path.resolve(entry))})
      : sass.compile(entry, options);
  }
  process.stdout.write(JSON.stringify(all));
}

function compare([sass, corpus, installed = here('..')]) {
  const lines = fs.readFileSync(here('../../gates/projects.txt'), 'utf8').split('\n');
  for (const line of lines.filter(line => /^\S/.test(line))) {
    const [name, folder, entry, load] = line.split(' ');
    const [theirs, ours] = [sass, installed].map(directory => {
      const args = [here('projects.mjs'), '--one', path.resolve(directory), entry, load];
      const done = spawnSync(process.execPath, args, {encoding: 'utf8', cwd: path.join(corpus, folder), maxBuffer: 2 ** 30});
      if (done.status !== 0) throw new Error(`${name}\n${done.stderr}`);
      return {...JSON.parse(done.stdout), printed: done.stderr};
    });
    const wrong = [];
    for (const style of ['expanded', 'compressed']) {
      for (const part of Object.keys(theirs[style])) {
        if (JSON.stringify(theirs[style][part]) !== JSON.stringify(ours[style][part])) wrong.push(`${style} ${part}`);
      }
    }
    if (theirs.printed !== ours.printed) wrong.push('messages');
    if (wrong.length > 0) process.exitCode = 1;
    console.log(`${name}: ${wrong.length > 0 ? `differs in ${wrong.join(', ')}` : 'the same'}, ${ours.printed.length} bytes printed`);
  }
}

if (process.argv[2] === '--one') one(process.argv.slice(3));
else compare(process.argv.slice(2));

// Asks Dart Sass what the fifteen projects should give, once, and stores it in
// target/expected for `compare projects`: each project printed normally and
// compressed, loaded in several ways, and with one setting changed at a time.
// usage: expected.mjs CORPUS_DIR
import {execSync, fork} from 'node:child_process';
import {createRequire} from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = name => fileURLToPath(new URL(name, import.meta.url));
const read = name => fs.readFileSync(here(name), 'utf8');
const out = here('../target/expected');
const processes = 8;

// How a stylesheet can load a project. The CSS, and even whether it compiles,
// depends on it.
const ways = {
  use: '@use "%";',
  forward: '@forward "%";',
  import: '@import "%";',
  twice: '@import "%"; @import "%";',
  rule: '.way { @import "%"; }',
  media: '@media print { @import "%"; }',
  'load-css': '@use "sass:meta"; @include meta.load-css("%");',
  'load-css-rule': '@use "sass:meta"; .way { @include meta.load-css("%"); }',
  'use-and-import': '@use "%"; .way { @import "%"; }',
};

function jobs(corpus) {
  const all = [];
  for (const block of read('projects.txt').trim().split(/\n(?! )/)) {
    const [project, how, ...settings] = block.split(/\n  /);
    const [name, folder, entry, load] = project.split(' ');
    const root = fs.realpathSync(path.join(corpus, folder));
    // Two have no entry that is Sass as it is.
    const own = here(`entries/${folder}.scss`), themes = fs.existsSync(own);
    const text = fs.readFileSync(themes ? own : path.join(root, entry), 'utf8');
    const add = (what, entry, text, style = 'expanded', from = load) => all.push({name: `${name}, ${what}`, root, entry, load: from, style, text});
    add('compressed', entry, text, 'compressed');
    add('expanded', entry, text);
    if (!themes) {
      const url = path.basename(entry).replace(/\.s[ac]ss$/, '').replace(/^_/, '');
      Object.entries(ways).forEach(([way, how], i) =>
        add(way, path.join(path.dirname(entry), 'way.scss'), how.replaceAll('%', url) + '\n', i % 2 ? 'compressed' : 'expanded'));
    }
    if (name === 'Bootstrap') add('inspect()', entry, read('entries/inspect.scss'));
    // "from <load path> as: <stylesheet with % for the setting>"
    const [, from, sheet] = how?.match(/^from (\S+) as: (.*)/) ?? [];
    for (const line of settings) add(line, 'changed.scss', sheet.replace('%', () => line) + '\n', 'expanded', from);
  }
  return all;
}

function compile(job, sass) {
  process.chdir(job.root);
  let said = '';
  process.stderr.write = text => { said += text; return true; };
  console.error = text => { said += text + '\n'; };
  const ask = verbose => {
    said = '';
    const {css, sourceMap} = sass.compileString(job.text, {url: pathToFileURL(path.join(job.root, job.entry)), sourceMap: true, verbose,
      style: job.style, syntax: job.entry.endsWith('.sass') ? 'indented' : 'scss', loadPaths: [path.join(job.root, job.load)], alertAscii: true, alertColor: false});
    return [css && css + '\n', [...sourceMap.sources.map(url => fileURLToPath(url)), sourceMap.mappings].join('\n'), said];
  };
  const [css, map, some] = ask(false), all = ask(true)[2];
  return {css, map, some, all};
}

if (process.send) {
  process.on('message', ({job, directory, index}) => {
    const {root, entry, load, style, text, name} = job;
    let files;
    try {
      files = {job: [name, root, entry, load, style].join('\n'), text, ...compile(job, createRequire(import.meta.url)(directory))};
    } catch (e) {
      files = null;
      process.stdout.write(`Dart Sass fails: ${name}: ${e.message.split('\n')[0]}\n`);
    }
    if (files) {
      fs.mkdirSync(path.join(out, `${index}`), {recursive: true});
      for (const [file, text] of Object.entries(files)) fs.writeFileSync(path.join(out, `${index}`, file), text);
    }
    process.send('next');
  });
} else {
  fs.rmSync(out, {recursive: true, force: true});
  const directory = execSync(`npx -y -p sass@1.109.0 -c 'dirname "$(realpath "$(which sass)")"' 2> /dev/null`, {encoding: 'utf8'}).trim();
  const list = jobs(process.argv[2]);
  let next = 0;
  for (let i = 0; i < processes; i++) {
    const child = fork(fileURLToPath(import.meta.url));
    const give = () => next < list.length ? child.send({job: list[next], directory, index: next++}) : child.kill();
    child.on('message', give);
    give();
  }
}

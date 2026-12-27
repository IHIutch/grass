// Compiles again what an edit concerns.
const fs = require('node:fs');
const path = require('node:path');
const {fileURLToPath} = require('node:url');
const {compileAll, paint} = require('./compile.cjs');
const {isDirectory, isStylesheet, isWithin, outputIn} = require('./options.cjs');
const platform = require('../platform.cjs');

// Some editors empty a file before they write it.
const pause = 25;

/** The same for all names that the system takes for one file. */
const isBlind = ['darwin', 'win32'].includes(process.platform);
const keyOf = file => (isBlind ? path.resolve(file).toLowerCase() : path.resolve(file));

/** What a stylesheet can call a file: without `_`, `.import` and its ending, or by its directory. */
function namesOf(file) {
  const key = keyOf(file);
  const name = path.basename(key).replace(/^_/, '').replace(/\.(scss|sass|css)$/, '').replace(/\.import$/, '');
  const whole = path.join(path.dirname(key), name);
  return name === 'index' ? [whole, path.dirname(key)] : [whole];
}

/** Watches, and compiles for as long as nobody stops it. */
async function watch(options) {
  const {sources, directories} = options;
  const wanted = [...directories.keys(), ...[...sources.values()].map(({source}) => path.dirname(source))];
  const watched = [...wanted, ...options.loadPaths].map(directory => {
    // One that doesn't exist may come later.
    while (!isDirectory(directory)) directory = path.dirname(directory);
    return directory;
  });
  const watcher = (await import('chokidar')).watch(watched, {
    usePolling: options.poll,
    ignoreInitial: true,
    // Tells that a file is gone a tenth of a second later. Because of that, `sass`
    // deletes no CSS after a file got another name if it polls, but does otherwise.
    atomic: options.poll,
    ignored: (file, stats) => stats?.isFile() === true && !isStylesheet(file),
  });
  let batch = new Map();
  let timer;
  let last = Promise.resolve();
  watcher.on('all', (event, file) => {
    if (!['add', 'change', 'unlink'].includes(event) || !isStylesheet(file)) return;
    batch.set(file, event === 'unlink');
    clearTimeout(timer);
    timer = setTimeout(() => {
      const now = batch;
      batch = new Map();
      last = last.then(() => handle(now)).catch(error => {
        console.error(`Unexpected exception:\n${error.stack}`);
        process.exitCode = 255;
        return watcher.close();
      });
    }, pause);
  });
  await new Promise(resolve => watcher.on('ready', resolve));

  const sessions = new platform.Sessions();
  // What the last compile of each entry loaded, and all names that led or could lead to a file.
  const known = new Map();
  // At the start only what is older than its files is compiled. Later that would miss
  // a file that was moved here with an old date.
  const compile = async (entries, isStart = false) => {
    for (const [key, {entry}] of known) if (!fs.existsSync(entry.source)) known.delete(key);
    const isFine = await compileAll(options, entries, isStart, sessions, (entry, {loaded, missed}) => {
      const files = loaded.filter(url => url.startsWith('file:')).map(url => fileURLToPath(url));
      const names = new Map(missed.flatMap(namesOf).map(name => [name, '']));
      for (const file of files.filter(file => keyOf(file) !== keyOf(entry.source))) {
        for (const name of namesOf(file)) names.set(name, path.extname(file));
      }
      known.set(keyOf(entry.source), {entry, files: new Set(files.map(keyOf)), names});
    });
    if (!isFine && options.stopOnError) await watcher.close();
    return isFine;
  };
  const outputOf = file => {
    const given = sources.get(path.resolve(file))?.destination;
    if (given !== undefined) return given;
    for (const [directory, destination] of directories) {
      const output = isWithin(directory, file) ? outputIn(directory, destination, file) : undefined;
      if (output !== undefined) return output;
    }
    return undefined;
  };
  const remove = file => {
    if (!fs.existsSync(file)) return;
    fs.rmSync(file);
    console.log(paint(options, 33, `Deleted ${file}.`));
  };
  /** Whether another file by one of its names changes what an entry gets. */
  const matters = ({names}, file) =>
    // One in plain CSS only counts if there is no other.
    namesOf(file).some(name => names.has(name) && !(path.extname(file) === '.css' && /^\.s/.test(names.get(name))));
  const handle = async events => {
    const entries = new Map();
    for (const [file, isGone] of events) {
      const [key, destination] = [keyOf(file), outputOf(file)];
      if (isGone) entries.delete(key);
      if (isGone && known.delete(key) && destination !== undefined) {
        remove(destination);
        remove(`${destination}.map`);
      }
      if (!isGone && destination !== undefined) entries.set(key, {source: file, destination});
      for (const [other, one] of known) {
        if (one.files.has(key) || matters(one, file)) entries.set(other, one.entry);
      }
    }
    if (entries.size > 0) await compile([...entries.values()]);
  };

  const first = compile([...sources.values()], true);
  last = first.then(() => {});
  if (!(await first) && options.stopOnError) return;
  console.log('Sass is watching for changes. Press Ctrl-C to stop.\n');
}

module.exports = {watch};

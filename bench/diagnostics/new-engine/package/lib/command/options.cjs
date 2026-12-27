// The arguments of the command, read and checked in the order in which Dart Sass does it.
const fs = require('node:fs');
const path = require('node:path');
const {Version, deprecations, select} = require('../deprecations.cjs');

/** A call that makes no sense. */
class UsageError extends Error {}
const fail = message => {
  throw new UsageError(message);
};

const words = text => text.split(' ');
// Those of these that aren't in `positive` have a form with `no-` too.
const flags = new Set([
  ...words('async charset color embed-source-map embed-sources error-css help indented interactive poll quiet'),
  ...words('quiet-deps source-map stdin stop-on-error trace unicode update verbose version watch'),
]);
const positive = new Set(words('help interactive update version watch'));
const texts = new Set(['precision', 'source-map-urls', 'style']);
const lists = new Set(words('fatal-deprecation future-deprecation load-path pkg-importer silence-deprecation'));
const allowed = {
  'pkg-importer': ['node'],
  'source-map-urls': ['relative', 'absolute'],
  style: ['expanded', 'compressed'],
};
const letters = {
  ...{I: 'load-path', c: 'color', h: 'help', i: 'interactive'},
  ...{p: 'pkg-importer', q: 'quiet', s: 'style', w: 'watch'},
};

/** The options that were given by name, and the other arguments. */
function read(args) {
  const [given, rest] = [new Map(), []];
  const set = (name, value, shown) => {
    const values = lists.has(name) && name !== 'load-path' ? value.split(',') : [value];
    const wrong = allowed[name] && values.find(one => !allowed[name].includes(one));
    if (wrong !== undefined) fail(`"${wrong}" is not an allowed value for option "${shown}".`);
    given.set(name, lists.has(name) ? [...(given.get(name) ?? []), ...values] : value);
  };
  args = [...args];
  const setNext = (name, shown) => {
    if (args.length === 0) fail(`Missing argument for "${shown}".`);
    set(name, args.shift(), shown);
  };
  while (args.length > 0) {
    const arg = args.shift();
    if (arg === '--') return {given, rest: [...rest, ...args]};
    const [, short, more] = /^-([a-zA-Z0-9]+)(.*)$/.exec(arg) ?? [];
    const [, long, , value] = /^--([\w-]*)(=(.*))?$/.exec(arg) ?? [];
    if (short) {
      const name = letters[short[0]];
      const isAlone = arg.length === 2;
      if (!name) fail(`Could not find an option ${isAlone ? 'or flag' : 'with short name'} "-${short[0]}".`);
      if (!flags.has(name)) {
        if (isAlone) setNext(name, arg);
        else set(name, arg.slice(2), arg.slice(0, 2));
        continue;
      }
      if (more) fail(`Option "-${short[0]}" is a flag and cannot handle value "${arg.slice(2)}".`);
      for (const letter of short) {
        if (!letters[letter]) fail(`Could not find an option with short name "-${letter}".`);
        if (!flags.has(letters[letter])) fail(`Option "-${letter}" must be a flag to be in a collapsed "-".`);
        given.set(letters[letter], true);
      }
    } else if (long === undefined) {
      rest.push(arg);
    } else if (flags.has(long)) {
      if (value !== undefined) fail(`Flag option "--${long}" should not be given a value.`);
      given.set(long, true);
    } else if (texts.has(long) || lists.has(long)) {
      if (value === undefined) setNext(long, `--${long}`);
      else set(long, value, `--${long}`);
    } else {
      const name = long.startsWith('no-') ? long.slice(3) : undefined;
      if (texts.has(name) || lists.has(name)) fail(`Cannot negate non-flag option "--${long}".`);
      if (positive.has(name)) fail(`Cannot negate option "--${long}".`);
      if (!flags.has(name)) fail(`Could not find an option named "--${long}".`);
      given.set(name, false);
    }
  }
  return {given, rest};
}

const isDirectory = file => fs.statSync(file, {throwIfNoEntry: false})?.isDirectory() ?? false;
const isFile = file => fs.statSync(file, {throwIfNoEntry: false})?.isFile() ?? false;
/** Whether it is a file or a directory inside of another one. */
function isWithin(directory, file) {
  const way = path.relative(directory, file);
  return way !== '' && way.split(path.sep)[0] !== '..' && !path.isAbsolute(way);
}
/** Unlike that of Node.js this keeps `./` and `..`, which messages show. */
const join = (directory, name) => directory + (/^$|[/\\]$/.test(directory) ? '' : path.sep) + name;
const isStylesheet = file => ['.scss', '.sass', '.css'].includes(path.extname(file));

/** The CSS file for a file in a source directory, or nothing if it gets none. */
function outputIn(directory, destination, file) {
  if (path.basename(file).startsWith('_') || !isStylesheet(file)) return undefined;
  const way = path.relative(directory, file);
  const output = join(destination, way.slice(0, way.length - path.extname(way).length) + '.css');
  if (path.resolve(output) === path.resolve(file)) return undefined;
  // What is written into the source directory is no source.
  return isWithin(directory, destination) && isWithin(destination, file) ? undefined : output;
}

function filesIn(directory) {
  return fs.readdirSync(directory).flatMap(name => {
    const file = join(directory, name);
    return isDirectory(file) ? filesIn(file) : [file];
  });
}

/** What `input:output` stands for. On Windows a path can start with `C:`. */
function split(arg) {
  const isDrive = at => /^[a-z]:./i.test(arg.slice(at));
  const at = arg.indexOf(':', isDrive(0) ? 2 : 0);
  if (arg.indexOf(':', at + (isDrive(at + 1) ? 3 : 1)) >= 0) fail(`"${arg}" may only contain one ":".`);
  return [arg.slice(0, at), arg.slice(at + 1)];
}
const hasColon = arg => arg.includes(':', /^[a-z]:./i.test(arg) ? 2 : 0);

/**
 * What to compile, by its whole path: `source` is missing for standard input and
 * `destination` for standard output. And the directories, for files that come later.
 */
function findSources(rest, {stdin, update, watch}) {
  const [sources, directories] = [new Map(), new Map()];
  const add = (source, destination) => {
    const key = source && path.resolve(source);
    sources.set(key, {source: sources.get(key)?.source ?? source, destination});
  };
  if (rest.length === 0 && !stdin) fail('Compile Sass to CSS.');
  if (rest.includes('')) fail('Invalid argument "".');
  const withColon = rest.filter(hasColon);
  const alone = rest.filter(arg => !hasColon(arg) && isDirectory(arg));
  if (rest.length === 0 || withColon.length + alone.length < rest.length) {
    if (withColon.length > 0) fail('Positional and ":" arguments may not both be used.');
    const what = stdin ? 'with --stdin' : 'when printing to stdout';
    if (stdin && rest.length > 1) fail('Only one argument is allowed with --stdin.');
    if (rest.length > 2) fail('Only two positional args may be passed.');
    if (!stdin && alone.length > 0) {
      const [first, target] = [alone[0], rest.at(-1)];
      const advice = `\nTo compile all CSS in "${first}" to "${target}", use \`sass ${first}:${target}\`.`;
      const isPair = first === rest[0] && !isFile(target);
      fail(`Directory "${first}" may not be a positional arg.${isPair ? advice : ''}`);
    }
    if (update && (stdin || rest.length === 1)) fail(`--update is not allowed ${what}.`);
    if (watch && (stdin || rest.length === 1)) fail(`--watch is not allowed ${what}.`);
    if (stdin) add(undefined, rest[0]);
    else add(rest[0] === '-' ? undefined : rest[0], rest[1]);
    return {sources, directories};
  }
  if (stdin) fail('--stdin may not be used with ":" arguments.');
  const seen = new Set();
  for (const arg of rest) {
    const [source, destination] = alone.includes(arg) ? [arg, arg] : split(arg);
    if (seen.has(source)) fail(`Duplicate source "${source}".`);
    seen.add(source);
    if (source === '-') {
      add(undefined, destination);
    } else if (isDirectory(source)) {
      directories.set(source, destination);
      for (const file of filesIn(source)) {
        const output = outputIn(source, destination, file);
        if (output !== undefined) add(file, output);
      }
    } else {
      add(source, destination);
    }
  }
  return {sources, directories};
}

function readDeprecations(given) {
  const known = (name, shown = name) =>
    Object.hasOwn(deprecations, name) ? name : fail(`Invalid deprecation "${shown}".`);
  const of = option => given.get(option) ?? [];
  const silenceDeprecations = of('silence-deprecation').map(name => known(name));
  const futureDeprecations = of('future-deprecation').map(name => known(name));
  const [fatal, excluded] = [new Set(), []];
  for (const name of of('fatal-deprecation')) {
    let version;
    if (name.startsWith('-')) {
      excluded.push(known(name.slice(1), name));
    } else if (name === 'dart-sass-2') {
      select(deprecations.dartSass2).forEach(id => fatal.add(id));
    } else if (/^\d+\.\d+\.\d+$/.test(name)) {
      version = Version.parse(name);
      const about = 'requires a version less than or equal to the current Dart Sass version.';
      const isLater = () => fail(`Invalid version ${name}. --fatal-deprecation ${about}`);
      select(version, isLater).forEach(id => fatal.add(id));
    } else {
      fatal.add(known(name));
    }
  }
  for (const id of excluded) {
    if (!fatal.delete(id)) fail(`The fatal deprecation "${id}" was excluded without first being included.`);
  }
  return {silenceDeprecations, futureDeprecations, fatalDeprecations: [...fatal]};
}

/** Whether to make a source map. */
function wantsMap(given, isPrinted) {
  if (given.get('source-map') === false) {
    const other = ['source-map-urls', 'embed-sources', 'embed-source-map'].find(name => given.has(name));
    return other ? fail(`--${other} isn't allowed with --no-source-map.`) : false;
  }
  if (!isPrinted) return true;
  const where = 'when printing to stdout';
  if (given.get('source-map-urls') === 'relative') fail(`--source-map-urls=relative isn't allowed ${where}.`);
  if (given.get('embed-source-map')) return true;
  const other = ['source-map', 'source-map-urls', 'embed-sources'].find(name => given.get(name));
  return other ? fail(`When printing to stdout, --${other} requires --embed-source-map.`) : false;
}

/** All that the arguments say. */
function parse(args) {
  const {given, rest} = read(args);
  const is = (name, otherwise = false) => given.get(name) ?? otherwise;
  if (is('help')) fail('Compile Sass to CSS.');
  if (given.has('poll') && !is('watch')) fail('--poll may not be passed without --watch.');
  const options = {
    ...{version: is('version'), interactive: is('interactive'), update: is('update'), watch: is('watch')},
    ...{poll: is('poll'), stopOnError: is('stop-on-error'), indented: is('indented'), quiet: is('quiet')},
    ...{embedSourceMap: is('embed-source-map'), absoluteUrls: is('source-map-urls') === 'absolute'},
    color: is('color', process.stdout.isTTY === true),
    loadPaths: is('load-path', []),
    /** The options for the API. */
    api: {
      ...{style: is('style', 'expanded'), charset: is('charset', true), sourceMapIncludeSources: is('embed-sources')},
      ...{quietDeps: is('quiet-deps'), verbose: is('verbose'), alertAscii: !is('unicode', true)},
    },
    packages: is('pkg-importer', []).length,
    /** Fills in what a compile needs, or stops at what doesn't fit together. */
    check() {
      Object.assign(options.api, readDeprecations(given));
      Object.assign(options, findSources(rest, {stdin: is('stdin'), update: options.update, watch: options.watch}));
      const outputs = [...options.sources.values()].map(({destination}) => destination);
      options.isPrinted = outputs.length === 1 && outputs[0] === undefined;
      options.api.sourceMap = wantsMap(given, options.isPrinted);
      options.errorCss = is('error-css', outputs.some(destination => destination !== undefined));
    },
    /** For --interactive, which compiles no files. */
    checkInteractive() {
      const other = 'stdin indented style source-map source-map-urls embed-sources embed-source-map update watch';
      const wrong = words(other).find(name => given.has(name));
      if (wrong) fail(`--${wrong} isn't allowed with --interactive.`);
      Object.assign(options.api, readDeprecations(given));
    },
  };
  Object.assign(options.api, {alertColor: options.color, loadPaths: options.loadPaths});
  return options;
}

/** What `--help` prints. */
function usage() {
  let text = fs.readFileSync(path.join(__dirname, 'usage.txt'), 'utf8').trimEnd();
  if (process.stdout.isTTY) text = text.replace(/^(━+ )(.*?)( ━+)$/gm, '$1\x1b[1m$2\x1b[0m$3');
  return process.platform === 'win32' ? text.replaceAll('━', '=') : text;
}

module.exports = {UsageError, parse, usage, isDirectory, isStylesheet, isWithin, outputIn};

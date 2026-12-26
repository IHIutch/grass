// The arguments of a compile, checked in the order in which Dart Sass does it.
const {readDeprecations} = require('./deprecations.cjs');
const {Logger, say} = require('./messages.cjs');
const platform = require('./platform.cjs');

/** The settings of all compiles that run now. */
const running = new Set();

/** Stops at what needs files if there are none. */
function needDisk(what) {
  if (!platform.hasDisk) throw new Error(`${what} is only available in Node.js.`);
}

function oneOf(names, value, what) {
  if (value != null && !names.includes(value)) throw new Error(`Unknown ${what} "${value}".`);
  return value ?? names[0];
}
const syntaxOf = value => oneOf(['scss', 'indented', 'css'], value, 'syntax');

function schemesOf(value) {
  if (value == null) return [];
  const schemes = typeof value === 'string' ? [value] : value;
  if (!Array.isArray(schemes)) {
    throw new Error(`nonCanonicalScheme must be a string or list of strings, was "${value}"`);
  }
  for (const scheme of schemes) {
    if (/^[a-z][a-z0-9+.-]*$/.test(scheme)) continue;
    throw new Error(`"${scheme}" isn't a valid URL scheme (for example "file").`);
  }
  return schemes;
}

/** How the native half asks an importer. */
function wayOf(importer) {
  if (importer == null) throw new Error('Importers may not be null.');
  if (importer instanceof platform.NodePackageImporter) return {kind: 'finder', schemes: []};
  const {canonicalize, load, findFileUrl} = importer;
  if (findFileUrl) {
    if (!canonicalize && !load) {
      needDisk('The findFileUrl() method of an importer');
      return {kind: 'finder', schemes: []};
    }
    throw new Error('An importer may not have a findFileUrl method as well as canonicalize and load methods.');
  }
  if (canonicalize && load) return {kind: 'importer', schemes: schemesOf(importer.nonCanonicalScheme)};
  throw new Error('An importer must have either canonicalize and load methods, or a findFileUrl method.');
}
const disk = directory => ({kind: 'disk', schemes: [], directory});

/**
 * What to compile: `entry` has a `text` or a `file`. All that a session needs to
 * be the right one is in `settings`.
 */
function readOptions(entry, options, isSync) {
  options ??= {};
  const {logger, importers = [], importer, functions, url} = options;
  const settings = {
    color: options.alertColor ?? platform.isTerminal(),
    ascii: options.alertAscii ?? false,
    quiet: logger === Logger.silent,
    drawn: !(logger?.warn && logger.debug),
    directory: platform.directory(),
    file: undefined,
    url: '',
  };
  // What refers to a function or a mixin has the context of its compile.
  const compile = {isSync, logger, settings, importers: [...(importers ?? [])], context: Symbol()};
  if (entry.file !== undefined) needDisk(`The compile${isSync ? '' : 'Async'}() method`);
  if (entry.file === undefined) {
    if (typeof entry.text !== 'string') throw new TypeError(`The source must be a string, not ${entry.text}.`);
    compile.text = entry.text;
    compile.syntax = syntaxOf(options.syntax);
    if (url != null) settings.url = new URL(url).href;
  } else {
    if (typeof entry.file !== 'string') throw new TypeError(`The path must be a string, not ${entry.file}.`);
    settings.file = platform.absolute(entry.file);
  }
  const loadPaths = [...(options.loadPaths ?? []), ...platform.loadPaths()];
  if (loadPaths.length > 0) needDisk('The loadPaths option');
  settings.quietDeps = options.quietDeps ?? false;
  settings.compressed = oneOf(['expanded', 'compressed'], options.style, 'output style') === 'compressed';
  settings.verbose = options.verbose ?? false;
  settings.charset = options.charset ?? true;
  settings.sourceMap = options.sourceMap ?? false;
  settings.includeSources = settings.sourceMap && (options.sourceMapIncludeSources ?? false);
  settings.importers = [...compile.importers.map(wayOf), ...loadPaths.map(at => disk(platform.absolute(at)))];
  // That of the entry is the last one. Only a path or a `file:` URL leads to the disk.
  compile.importers[settings.importers.length] = importer;
  const isOnDisk = importer == null || entry.file !== undefined;
  settings.importers.push(isOnDisk ? (platform.hasDisk ? disk() : {kind: 'nothing', schemes: []}) : wayOf(importer));
  compile.functions = Object.entries(functions ?? {});
  settings.functions = compile.functions.map(([signature]) => signature);
  const warn = (message, deprecation) => {
    let title = deprecation ? `DEPRECATION WARNING [${deprecation}]` : 'WARNING';
    if (settings.color) {
      const more = deprecation ? ` [\x1b[34m${deprecation}\x1b[0m]` : '';
      title = `\x1b[33m\x1b[1m${deprecation ? 'Deprecation Warning' : 'Warning'}\x1b[0m${more}`;
    }
    say([{deprecation, message, text: `${title}: ${message}\n`}], logger);
  };
  Object.assign(settings, readDeprecations(options, warn));
  return compile;
}

module.exports = {readOptions, syntaxOf, running};

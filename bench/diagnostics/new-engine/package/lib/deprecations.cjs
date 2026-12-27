// The deprecations of Dart Sass 1.109.0, and the options that choose some.
const platform = require('./platform.cjs');

class Version {
  constructor(major, minor, patch) {
    for (const [name, value] of Object.entries({Major: major, Minor: minor, Patch: patch})) {
      if (value < 0) throw new Error(`Invalid argument(s): ${name} version must be non-negative.`);
    }
    Object.assign(this, {major, minor, patch});
  }
  static parse(text) {
    const parts = /^(\d+)\.(\d+)\.(\d+)$/.exec(text);
    if (!parts) throw new Error(`FormatException: Could not parse "${text}".`);
    return new Version(...parts.slice(1).map(Number));
  }
  toString() {
    return `${this.major}.${this.minor}.${this.patch}`;
  }
}
const isAfter = (a, b) => (a.major - b.major || a.minor - b.minor || a.patch - b.patch) > 0;
const current = new Version(1, 109, 0);

// The name, when it began and ended, and what it is about.
const all = [
  ['call-string', '0.0.0', null, 'Passing a string directly to meta.call().'],
  ['elseif', '1.3.2', null, '@elseif.'],
  ['moz-document', '1.7.2', null, '@-moz-document.'],
  ['relative-canonical', '1.14.2', null, 'Imports using relative canonical URLs.'],
  ['new-global', '1.17.2', null, 'Declaring new variables with !global.'],
  ['color-module-compat', '1.23.0', null, 'Using color module functions in place of plain CSS functions.'],
  ['slash-div', '1.33.0', null, '/ operator for division.'],
  ['bogus-combinators', '1.54.0', null, 'Leading, trailing, and repeated combinators.'],
  ['strict-unary', '1.55.0', null, 'Ambiguous + and - operators.'],
  ['function-units', '1.56.0', null, 'Passing invalid units to built-in functions.'],
  ['duplicate-var-flags', '1.62.0', null, 'Using !default or !global multiple times for one variable.'],
  ['null-alpha', '1.62.3', null, 'Passing null as alpha in the JS API.'],
  ['abs-percent', '1.65.0', null, 'Passing percentages to the Sass abs() function.'],
  ['fs-importer-cwd', '1.73.0', null, 'Using the current working directory as an implicit load path.'],
  ['css-function-mixin', '1.76.0', '1.94.0', 'Function and mixin names beginning with --.'],
  ['mixed-decls', '1.77.7', '1.92.0', 'Declarations after or between nested rules.'],
  ['feature-exists', '1.78.0', null, 'meta.feature-exists'],
  ['color-4-api', '1.79.0', null, 'Certain uses of built-in sass:color functions.'],
  ['color-functions', '1.79.0', null, 'Using global color functions instead of sass:color.'],
  ['legacy-js-api', '1.79.0', null, 'Legacy JS API.'],
  ['import', '1.80.0', null, '@import rules.'],
  ['global-builtin', '1.80.0', null, 'Global built-in functions that are available in sass: modules.'],
  ['type-function', '1.86.0', '1.92.0', 'Functions named "type".'],
  ['compile-string-relative-url', '1.88.0', null, 'Passing a relative url to compileString().'],
  ['misplaced-rest', '1.91.0', null, 'A rest parameter before a positional or named parameter.'],
  ['with-private', '1.92.0', null, 'Configuring private variables in @use, @forward, or load-css().'],
  ['if-function', '1.95.0', null, 'The Sass if($condition, $if-true, $if-false) function.'],
  ['function-name', '1.98.0', null, 'Uppercase reserved function names.'],
  ['adjacent-compounds', '1.100.0', null, 'Adjacent compound selectors like `[class]a`.'],
  ['deprecation-version', '1.107.0', null, 'Selecting versions beyond the current one for `fatalDeprecations`.'],
  ['color-opacity', '1.109.0', null, 'The `color.alpha()` and `color.opacity()` functions.'],
  ['meta-escape', '1.109.0', null, 'Passing escaped strings to `sass:meta` functions.'],
];
const version = text => (text ? Version.parse(text) : null);
const deprecations = {};
for (const [id, since, until, description] of all) {
  const status = until ? 'obsolete' : 'active';
  deprecations[id] = {id, status, description, deprecatedIn: version(since), obsoleteIn: version(until)};
}
const user = {status: 'user', description: null, deprecatedIn: null, obsoleteIn: null};
deprecations['user-authored'] = {id: 'user-authored', ...user};
const later = ['color-module-compat', 'import', 'global-builtin', 'if-function'];
const dartSass2 = {include: new Version(1, 105, 0), exclude: later.map(id => deprecations[id])};
Object.defineProperty(deprecations, 'dartSass2', {value: dartSass2});

/** The deprecations that an option names. `warn` gets what is wrong with it. */
function choose(chosen, warn) {
  return (Array.isArray(chosen) ? chosen : chosen == null ? [] : [chosen]).flatMap(one => {
    const id = typeof one === 'string' ? one : one?.id;
    if (id === undefined) warn(`Unknown deprecation value "${platform.show(one)}".`);
    else if (!Object.hasOwn(deprecations, id) || id === 'dartSass2') warn(`Invalid deprecation "${id}".`);
    else return [id];
    return [];
  });
}

/** The same for an option that also takes versions and differences. */
function select(chosen, warn) {
  if (Array.isArray(chosen)) return chosen.flatMap(one => select(one, warn));
  if (chosen instanceof Version) {
    if (isAfter(chosen, current)) {
      const about = 'is beyond the current version of Dart Sass. Selecting deprecations from later versions is';
      const link = 'More info: http://sass-lang.com/d/deprecation-version';
      const text = `Version "${chosen}" ${about} deprecated and will be an error in Dart Sass 3.0.\n\n${link}`;
      warn(text, 'deprecation-version');
    }
    const isIn = ({status, deprecatedIn}) => status === 'active' && !isAfter(deprecatedIn, chosen);
    return Object.values(deprecations).filter(isIn).map(({id}) => id);
  }
  if (typeof chosen === 'string' || chosen == null || 'id' in chosen) return choose(chosen, warn);
  const included = new Set(select(chosen.include, warn));
  for (const id of choose(chosen.exclude, warn)) {
    if (included.delete(id)) continue;
    throw new Error(
      `The deprecation "${id}" was excluded from a DeprecationSelectorDifference that didn't include it.`,
    );
  }
  return [...included];
}

/** What the three options about deprecations mean. */
function readDeprecations(options, warn) {
  const fatal = new Set(select(options.fatalDeprecations, warn));
  const silence = new Set(choose(options.silenceDeprecations, warn));
  const future = new Set(choose(options.futureDeprecations, warn));
  const isObsolete = id => deprecations[id].status === 'obsolete';
  for (const id of fatal) {
    if (isObsolete(id)) {
      warn(`${id} deprecation is obsolete, so does not need to be made fatal.`);
    } else if (silence.has(id)) {
      warn(`Ignoring setting to silence ${id} deprecation, since it has also been made fatal.`);
    }
  }
  for (const id of silence) {
    if (id === 'user-authored') {
      warn('User-authored deprecations should not be silenced.');
    } else if (isObsolete(id)) {
      const about = 'If you were previously silencing it, your code may now behave in unexpected ways.';
      warn(`${id} deprecation is obsolete. ${about}`);
    }
  }
  for (const id of future) {
    warn(`${id} is not a future deprecation, so it does not need to be explicitly enabled.`);
  }
  return {fatal: [...fatal], silence: [...silence]};
}

module.exports = {Version, deprecations, select, readDeprecations};

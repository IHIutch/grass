// What the classes in `value`, which are copied from `sass-embedded`, use from the rest of it.
const {List} = require('immutable');
const {deprecations} = require('./deprecations.cjs');
const {running} = require('./options.cjs');

const asImmutableList = all => (List.isList(all) ? all : List(all));
const valueError = (message, name) => new Error(name ? `$${name}: ${message}.` : `${message}.`);

/** Says that a program uses something old. Nobody knows for which compile, so all that run have a say. */
function warnForHostSideDeprecation(message, {id}) {
  const all = [...running];
  const text = `Deprecation [${id}]: ${message}`;
  if (all.length > 0 && all.every(({fatal}) => fatal.includes(id))) throw new Error(text);
  if (!all.some(({silence}) => silence.includes(id))) console.warn(text);
}

module.exports = {asImmutableList, valueError, deprecations, warnForHostSideDeprecation};

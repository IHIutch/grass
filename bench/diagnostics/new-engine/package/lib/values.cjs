// Sass values in JavaScript, and how they come from the native half and go back:
// as one flat list of numbers and texts. native/src/values.rs says what is in it.
const {OrderedMap} = require('immutable');
const {Value} = require('./value/index.js');
const {SassArgumentList} = require('./value/argument-list.js');
const {SassBoolean, sassTrue, sassFalse} = require('./value/boolean.js');
const {SassCalculation, CalculationOperation, CalculationInterpolation} = require('./value/calculations.js');
const {SassColor} = require('./value/color.js');
const {SassFunction} = require('./value/function.js');
const {SassList} = require('./value/list.js');
const {SassMap} = require('./value/map.js');
const {SassMixin} = require('./value/mixin.js');
const {SassModule} = require('./value/module.js');
const {sassNull} = require('./value/null.js');
const {SassNumber} = require('./value/number.js');
const {SassString} = require('./value/string.js');

const kinds = ['null', 'true', 'false', 'number', 'quoted', 'unquoted', 'color', 'list', 'arguments', 'map'];
kinds.push('calculation', 'operation', 'function', 'mixin', 'module');
const kind = Object.fromEntries(kinds.map((name, i) => [name, i]));
const separators = [',', ' ', '/', null];
const references = {function: SassFunction, mixin: SassMixin, module: SassModule};
const rgb = ['red', 'green', 'blue'];
const channels = {
  hsl: ['hue', 'saturation', 'lightness'],
  hwb: ['hue', 'whiteness', 'blackness'],
  lab: ['lightness', 'a', 'b'],
  oklab: ['lightness', 'a', 'b'],
  lch: ['lightness', 'chroma', 'hue'],
  oklch: ['lightness', 'chroma', 'hue'],
  xyz: ['x', 'y', 'z'],
  'xyz-d50': ['x', 'y', 'z'],
};

// How Sass wrote what an object can't hold: a color as `#F00`, a number as
// `1/2`. Values never change, so whoever returns the object means the same.
const written = new WeakMap();

/** The arguments of a call. `context` stands for the compile. */
function readValues(parts, context) {
  let at = 0;
  const lists = [];
  const next = () => parts[at++];
  const all = read => Array.from({length: next()}, read);
  const number = () => {
    const from = at - 1;
    const result = new SassNumber(next(), {numeratorUnits: all(next), denominatorUnits: all(next)});
    if (next()) {
      for (let i = 0; i < 2; i++) at++, number();
      written.set(result, parts.slice(from, at));
    }
    return result;
  };
  const color = () => {
    const from = at - 1;
    const space = next();
    const names = [...(channels[space] ?? rgb), 'alpha'];
    const result = new SassColor({space, ...Object.fromEntries(names.map(name => [name, next()]))});
    at += 2;
    written.set(result, parts.slice(from, at));
    return result;
  };
  const read = () => {
    const name = kinds[next()];
    switch (name) {
      case 'null':
        return sassNull;
      case 'true':
        return sassTrue;
      case 'false':
        return sassFalse;
      case 'number':
        return number();
      case 'quoted':
      case 'unquoted':
        return new SassString(next(), {quotes: name === 'quoted'});
      case 'color':
        return color();
      case 'list': {
        const [separator, brackets] = [separators[next()], next() === 1];
        return new SassList(all(read), {separator, brackets});
      }
      case 'arguments': {
        const [separator, items] = [separators[next()], all(read)];
        const list = new SassArgumentList(items, OrderedMap(all(() => [next(), read()])), separator);
        lists.push(list);
        return list;
      }
      case 'map':
        return new SassMap(OrderedMap(all(() => [read(), read()])));
      case 'calculation':
        return new SassCalculation(next(), all(read));
      case 'operation':
        return new CalculationOperation(next(), read(), read());
      default:
        return new references[name](next(), context);
    }
  };
  return {values: all(read), lists};
}

/** The same for the result, after which of the lists of arguments it looked at the names. */
function writeValue(value, lists, context) {
  const parts = [lists.length, ...lists.map(list => (list.keywordsAccessed ? 1 : 0))];
  const all = (values, write) => {
    parts.push(values.length);
    values.forEach(write);
  };
  const write = value => {
    const known = written.get(value);
    if (known) {
      parts.push(...known);
    } else if (value === sassNull) {
      parts.push(kind.null);
    } else if (value === sassTrue || value === sassFalse) {
      parts.push(value === sassTrue ? kind.true : kind.false);
    } else if (value instanceof SassNumber) {
      const [above, below] = [value.numeratorUnits, value.denominatorUnits];
      parts.push(kind.number, value.value, above.size, ...above, below.size, ...below, 0);
    } else if (value instanceof SassString) {
      parts.push(value.hasQuotes ? kind.quoted : kind.unquoted, value.text);
    } else if (value instanceof SassColor) {
      const alpha = value.isChannelMissing('alpha') ? null : value.alpha;
      parts.push(kind.color, value.space, ...value.channelsOrNull, alpha, null, 0);
    } else if (value instanceof SassArgumentList) {
      parts.push(kind.arguments, separators.indexOf(value.separator));
      all(value.asList.toArray(), write);
      all([...value.keywordsInternal], ([name, value]) => (parts.push(name), write(value)));
    } else if (value instanceof SassList) {
      parts.push(kind.list, separators.indexOf(value.separator), value.hasBrackets ? 1 : 0);
      all(value.asList.toArray(), write);
    } else if (value instanceof SassMap) {
      parts.push(kind.map);
      all([...value.contents], ([key, value]) => (write(key), write(value)));
    } else if (value instanceof SassCalculation) {
      if (!/^(calc|clamp|min|max)$/.test(value.name)) {
        throw `Invalid argument(s): "${value.name}" is not a recognized calculation type.`;
      }
      parts.push(kind.calculation, value.name);
      all(value.arguments.toArray(), write);
    } else if (value instanceof CalculationOperation) {
      parts.push(kind.operation, value.operator);
      write(value.left);
      write(value.right);
    } else if (value instanceof CalculationInterpolation) {
      parts.push(kind.unquoted, `(${value.value})`);
    } else {
      const name = Object.keys(references).find(name => value instanceof references[name]);
      if (!name) throw `${value} is not a sass.Value.`;
      if (value.callback) throw 'Functions made with `new sass.SassFunction()` are not supported yet by this compiler.';
      if (value.compileContext !== context) throw `${value} does not belong to current compilation.`;
      parts.push(kind[name], value.id);
    }
  };
  write(value);
  return parts;
}

module.exports = {
  ...{Value, SassArgumentList, SassBoolean, SassCalculation, SassColor, SassFunction, SassList, SassMap, SassMixin},
  ...{SassModule, SassNumber, SassString, CalculationOperation, CalculationInterpolation},
  ...{sassNull, sassTrue, sassFalse, readValues, writeValue},
};

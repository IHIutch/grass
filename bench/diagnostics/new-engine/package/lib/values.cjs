// The classes of Sass values. They are copied from `sass-embedded`, see ../copy-values.sh.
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

module.exports = {
  ...{Value, SassArgumentList, SassBoolean, SassCalculation, SassColor, SassFunction, SassList, SassMap, SassMixin},
  ...{SassModule, SassNumber, SassString, CalculationOperation, CalculationInterpolation},
  ...{sassNull, sassTrue, sassFalse},
};

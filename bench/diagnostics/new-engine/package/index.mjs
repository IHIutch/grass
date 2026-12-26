// The same for `import`. Dart Sass has a default export too, which it advises against.
import sass from './index.cjs';

export const {
  compile,
  compileString,
  compileAsync,
  compileStringAsync,
  initCompiler,
  initAsyncCompiler,
  Compiler,
  AsyncCompiler,
  Exception,
  Logger,
  Version,
  deprecations,
  info,
  Value,
  SassBoolean,
  SassArgumentList,
  SassCalculation,
  SassColor,
  SassFunction,
  SassMixin,
  SassModule,
  SassList,
  SassMap,
  SassNumber,
  SassString,
  CalculationOperation,
  CalculationInterpolation,
  sassNull,
  sassTrue,
  sassFalse,
  NodePackageImporter,
  render,
  renderSync,
  types,
  NULL,
  TRUE,
  FALSE,
} = sass;

let isSaid = false;
export default new Proxy(sass, {
  get(all, name) {
    if (!isSaid && typeof name === 'string') {
      isSaid = true;
      console.error(
        "`import sass from 'sass'` is deprecated.\nPlease use `import * as sass from 'sass'` instead.",
      );
    }
    return all[name];
  },
});

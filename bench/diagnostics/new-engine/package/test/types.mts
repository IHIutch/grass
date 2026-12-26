// What someone writes in TypeScript with this package. It only has to compile:
//   tsc --noEmit --strict --module nodenext --target esnext --typeRoots none test/types.mts
import {OrderedMap} from 'immutable';
import * as sass from 'sass';
import type {CompileResult, Exception, FileImporter, Importer, Logger, Options, StringOptions} from 'sass';

const memory: Importer<'sync'> = {
  canonicalize: (url, {fromImport, containingUrl}) => (fromImport ? containingUrl : new URL(`memory:${url}`)),
  load: url => ({contents: `/* ${url} */`, syntax: 'scss', sourceMapUrl: url}),
  nonCanonicalScheme: ['memory'],
};
const later: Importer = {canonicalize: async url => new URL(url), load: async () => null};
const finder: FileImporter<'sync'> = {findFileUrl: url => new URL(url)};
const logger: Logger = {
  warn(message, options) {
    if (options.deprecation) console.log(options.deprecationType.id, options.span?.start.line);
    else console.log(message, options.stack);
  },
  debug: (message, {span}) => console.log(message, span.url),
};
const options: Options<'sync'> = {
  importers: [memory, finder],
  loadPaths: ['src'],
  logger,
  style: 'compressed',
  sourceMap: true,
  silenceDeprecations: ['import', sass.deprecations['color-functions']],
  fatalDeprecations: [new sass.Version(1, 80, 0), 'mixed-decls'],
};
const text: StringOptions<'sync'> = {...options, url: new URL('memory:entry'), importer: memory, syntax: 'indented'};

const results: CompileResult[] = [sass.compile('a.scss', options), sass.compileString('a {b: c}', text)];
const promise: Promise<CompileResult> = sass.compileStringAsync('a {b: c}', {importers: [memory, later]});
const urls: URL[] = results.flatMap(({loadedUrls}) => loadedUrls);
const mappings: string | undefined = results[0]?.sourceMap?.mappings;
const compiler: sass.Compiler = sass.initCompiler();
compiler.compileString('');
compiler.dispose();
sass.initAsyncCompiler().then(async (all: sass.AsyncCompiler) => (await all.compileAsync('a.scss'), all.dispose()));
try {
  sass.compileString('a {', {logger: sass.Logger.silent});
} catch (error) {
  if (error instanceof sass.Exception) console.log(error.sassMessage, error.span.start.column, error.sassStack);
}

const number: sass.SassNumber = new sass.SassNumber(1, {numeratorUnits: ['px']}).convert(['in'], []);
const name: sass.SassString = new sass.SassString('a', {quotes: false});
const list: sass.SassList = new sass.SassList([number, name, sass.sassNull], {separator: ' ', brackets: true});
const map: sass.SassMap = new sass.SassMap(OrderedMap([[name, list]]));
const color: sass.SassColor = new sass.SassColor({lightness: 0.5, a: 0.1, b: null, space: 'oklab'}).toSpace('rgb');
const sum = new sass.CalculationOperation('+', number, new sass.CalculationInterpolation('b'));
const calculation: sass.SassCalculation = sass.SassCalculation.min([sum, number]);
const names: sass.SassArgumentList = new sass.SassArgumentList([number], {color}, ',');
const yes: sass.SassBoolean = names.keywords.has('color') ? sass.sassTrue : sass.sassFalse;
const all: sass.Value[] = [number, name, list, map, color, calculation, names, yes];
const what = (value: sass.Value): sass.Value | null => {
  if (value instanceof sass.SassFunction || value instanceof sass.SassMixin || value instanceof sass.SassModule) return null;
  const channel: number = value.assertColor('color').channel('red', {space: 'rgb'});
  return new sass.SassNumber(channel).coerceToMatch(value.assertNumber()) ?? value.realNull;
};
const place = ({span}: Exception): string => `${span.url}:${span.start.line}`;
void [promise, urls, mappings, place, all, what];

const first: sass.CustomFunction<'sync'> = args => args[0]!;
sass.compileString('', {functions: {'first($a)': first}});
sass.compileStringAsync('', {functions: {'first($a)': ([a]) => a!, 'later($a)': async ([a]) => a!}});
// @ts-expect-error A promise is too late here.
sass.compileString('', {functions: {'later($a)': async ([a]) => a!}});
// @ts-expect-error Only Sass can make one.
void new sass.SassFunction('f($a)', args => args[0]);
sass.compileString('', {importers: [new sass.NodePackageImporter(), new sass.NodePackageImporter('a')]});
// @ts-expect-error The old API is missing.
sass.renderSync({});

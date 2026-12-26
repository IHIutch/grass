// What someone writes in TypeScript with this package. It only has to compile:
//   tsc --noEmit --strict --module nodenext --target esnext --typeRoots none test/types.mts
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
const place = ({span}: Exception): string => `${span.url}:${span.start.line}`;
void [promise, urls, mappings, place];

// @ts-expect-error Functions are missing.
sass.compileString('', {functions: {}});
// @ts-expect-error Values are missing.
void sass.SassColor;
// @ts-expect-error `pkg:` URLs are missing.
void new sass.NodePackageImporter();
// @ts-expect-error The old API is missing.
sass.renderSync({});

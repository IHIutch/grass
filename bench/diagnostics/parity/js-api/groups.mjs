// Which feature a test of the JavaScript API is about: by its file, and in
// files about several features also by its name.
const promises = /async|promise/i;

const byFile = [
  [/^legacy\/value\//, 'Legacy: values (types)'],
  [/^legacy\/function/, 'Legacy: functions'],
  [/^legacy\/importer/, 'Legacy: importers'],
  [/^legacy\/source-map/, 'Legacy: source maps'],
  [/^legacy\/render/, 'Legacy: render, renderSync'],
  [/^compiler\./, name => `Compilers that stay: ${promises.test(name) ? 'initAsyncCompiler' : 'initCompiler'}`],
  [/^compile\./, name => {
    if (promises.test(name)) return 'Compiling: with promises';
    if (/ error |errors?$/.test(name)) return 'Compiling: errors with places';
    if (name.includes('loadedUrls')) return 'Compiling: loadedUrls';
    if (/loadPaths|relative loads/.test(name)) return 'Compiling: finding files';
    if (name.includes('sourceMap')) return 'Compiling: source maps';
    return 'Compiling: syntax, style and charset';
  }],
  [/^deprecations/, name =>
    name.startsWith('deprecation type') ? 'Messages: the list of deprecations' : 'Messages: silence, fatal and future'],
  [/^logger/, 'Messages: logger'],
  [/^node-package-importer/, 'Importers: NodePackageImporter'],
  [/^importer/, name => {
    if (/async/i.test(name)) return 'Importers: with promises';
    if (name.includes('FileImporter')) return 'Importers: findFileUrl';
    return 'Importers: canonicalize and load';
  }],
  [/^function/, name => {
    if (name.startsWith('asynchronously')) return 'Functions: with promises';
    if (name.startsWith('rejects a function signature')) return 'Functions: signatures';
    return 'Functions: calls';
  }],
  [/^value\/color/, 'Values: SassColor'],
  [/^value\/number/, 'Values: SassNumber'],
  [/^value\/string/, 'Values: SassString'],
  [/^value\/(argument-)?list/, 'Values: SassList, SassArgumentList'],
  [/^value\/map/, 'Values: SassMap'],
  [/^value\/calculation/, 'Values: SassCalculation'],
  [/^value\/(boolean|null)/, 'Values: sassTrue, sassFalse, sassNull'],
  [/^value\/(function|mixin|module)/, 'Values: SassFunction, SassMixin, SassModule'],
];

export function groupOf(file, name) {
  const group = byFile.find(([pattern]) => pattern.test(file))?.[1];
  if (!group) throw new Error(`No group for ${file}`);
  return typeof group === 'string' ? group : group(name);
}

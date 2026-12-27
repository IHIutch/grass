// What the package takes from Node.js.
const fs = require('node:fs');
const path = require('node:path');
const {inspect} = require('node:util');
const isNative = require('./engine.cjs') !== undefined;
const {NodePackageImporter, findInPackages} = require('./packages.cjs');

// Tells tests what each compile did. It costs nothing if nobody listens.
const channel = require('node:diagnostics_channel').channel('sass:compile');

/** Compiles in WebAssembly, where no addon loads. */
function inWasm() {
  const disk = require('./disk.cjs');
  let engine;
  const now = () => (engine ??= new WebAssembly.Module(fs.readFileSync(path.join(__dirname, '../engine.wasm'))));
  const absolute = file => disk.inside(platform.absolute(file));
  return {...require('./wasm.cjs')({now, later: async () => now()}, disk), absolute};
}

const platform = {
  hasDisk: true,
  absolute: file => (path.isAbsolute(file) ? file : process.cwd() + path.sep + file),
  /** The current directory, which messages show paths from. */
  directory: () => (process.platform === 'win32' ? `/${process.cwd().replaceAll('\\', '/')}` : process.cwd()),
  loadPaths: () => process.env.SASS_PATH?.split(path.delimiter) ?? [],
  isTerminal: () => process.stdout.isTTY === true,
  print: text => process.stderr.write(`${text}\n`),
  show: inspect,
  publish: done => channel.publish(done),
  NodePackageImporter,
  findInPackages,
};
Object.assign(require('./platform.cjs'), platform, isNative ? require('./run.cjs') : inWasm());

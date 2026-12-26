// What the package takes from Node.js.
const path = require('node:path');
const {inspect} = require('node:util');
const {NodePackageImporter, findInPackages} = require('./packages.cjs');
const {runSync, runAsync} = require('./run.cjs');
const {Sessions} = require('./sessions.cjs');

// Tells tests what each compile did. It costs nothing if nobody listens.
const channel = require('node:diagnostics_channel').channel('sass:compile');

Object.assign(require('./platform.cjs'), {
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
  runSync,
  runAsync,
  Sessions,
});

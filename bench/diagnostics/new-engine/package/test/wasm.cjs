// The package as it is in browsers, but in Node.js: the tests take this file for a
// package. Messages go where Node.js has them.
const fs = require('node:fs');
const path = require('node:path');

const engine = new WebAssembly.Module(fs.readFileSync(path.join(__dirname, '../engine.wasm')));
const web = require('../lib/web.cjs')({now: () => engine, later: async () => engine});
web.directory = () => process.cwd();
web.print = text => process.stderr.write(`${text}\n`);
module.exports = require('../lib/api.cjs');

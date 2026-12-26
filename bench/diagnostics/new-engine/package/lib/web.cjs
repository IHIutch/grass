// What the package takes from places without Node.js, which have no files.
const wasm = require('./wasm.cjs');

class NodePackageImporter {
  constructor() {
    throw new Error('The Node package importer cannot be used without a filesystem.');
  }
}

/** `engine` is where the WebAssembly comes from, see wasm.cjs. */
module.exports = engine =>
  Object.assign(require('./platform.cjs'), {
    hasDisk: false,
    /** Where the page is. */
    directory: () => /^https?:[^?#]*\//.exec(globalThis.location?.href)?.[0] ?? '',
    loadPaths: () => [],
    isTerminal: () => false,
    print: text => console.error(text),
    show: String,
    publish() {},
    NodePackageImporter,
    // Compiles that follow each other share nothing yet.
    Sessions: class {
      close() {}
    },
    ...wasm(engine),
  });

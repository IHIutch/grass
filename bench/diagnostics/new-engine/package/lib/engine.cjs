// The addon for this system, or nothing if there is none or it doesn't load. Then
// Node.js gets the WebAssembly. `SASS_SHOW_ENGINE=1` prints which one it is.
const fs = require('node:fs');

/** Whether this process uses the C library of Alpine. A system can have both. */
function isMusl() {
  try {
    return fs.readFileSync('/proc/self/maps', 'utf8').includes('/ld-musl-');
  } catch {
    return false;
  }
}

const {arch, env, platform} = process;
const file = `engine.${platform}-${arch}${platform === 'linux' && isMusl() ? '-musl' : ''}.node`;
let engine;
let shown = file;
try {
  engine = require(`../${file}`);
} catch (error) {
  shown = `WebAssembly, since ${file} doesn't load: ${error.message.split('\n')[0]}`;
}
if (env.SASS_SHOW_ENGINE) process.stderr.write(`Sass runs with ${shown}\n`);
module.exports = engine;

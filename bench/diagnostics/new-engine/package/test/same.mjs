// Does the same with Dart Sass and with this package, and shows what differs:
//   node test/same.mjs DIRECTORY_OF_SASS [PACKAGE]
// The package can be wasm.cjs next to this file.
import {createRequire} from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {isDeepStrictEqual} from 'node:util';

const require = createRequire(import.meta.url);
const cases = require('./cases.cjs');
const ours = path.resolve(process.argv[3] ?? path.join(path.dirname(fileURLToPath(import.meta.url)), '..'));
const packages = [path.resolve(process.argv[2]), ours].map(directory => require(directory));
/** What differs on purpose or can't be the same yet, with the reason. */
const known = JSON.parse(fs.readFileSync(new URL('known.json', import.meta.url), 'utf8'));

// With `~`, which Node.js writes as `%7E` in a URL. Dart Sass doesn't.
const directory = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'same~'));
process.on('exit', () => {
  // Windows keeps the directory that a program is in.
  process.chdir('/');
  fs.rmSync(directory, {recursive: true});
});
for (const [file, text] of Object.entries(cases.files)) {
  fs.mkdirSync(path.dirname(path.join(directory, file)), {recursive: true});
  fs.writeFileSync(path.join(directory, file), text);
}
fs.chmodSync(path.join(directory, '_hidden.scss'), 0);
process.chdir(directory);

/** Everything that someone could see. */
async function look(run, sass) {
  const printed = [];
  const {write} = process.stderr;
  process.stderr.write = text => printed.push(String(text));
  let result;
  try {
    result = await run(sass);
    if (result?.css !== undefined) result = {...result, loadedUrls: result.loadedUrls.map(String)};
  } catch (error) {
    const {message, sassMessage, sassStack} = error;
    const first = String(error.stack).split('\n')[0].replace(/^Error: /, '');
    result = {error: message, first, sassMessage, sassStack, is: error instanceof sass.Exception, text: String(error).replace(/^Error: /, '')};
  } finally {
    process.stderr.write = write;
  }
  return {result: JSON.parse(JSON.stringify(result) ?? 'null'), printed: printed.join('')};
}

/** Whether it says that it has no files, or just finds none, as WebAssembly must. */
const isWasm = ours.endsWith('wasm.cjs');
const lacksDisk = ({result}) => isWasm && /only available in Node\.js|without a filesystem|find stylesheet/.test(result?.error);

const count = {same: 0, known: 0, disk: 0, other: 0};
for (const {name, run} of cases(directory)) {
  const [theirs, mine] = [await look(run, packages[0]), await look(run, packages[1])];
  if (isDeepStrictEqual(theirs, mine)) {
    count.same++;
    continue;
  }
  if (lacksDisk(mine)) {
    count.disk++;
    continue;
  }
  const reason = known.find(([pattern]) => new RegExp(pattern).test(name.replaceAll(directory, '')))?.[1];
  count[reason ? 'known' : 'other']++;
  if (!reason || process.env.ALL) console.log(`## ${name}\n  ${JSON.stringify(theirs)}\n  ${JSON.stringify(mine)}\n  ${reason ?? ''}`);
}
console.log(count);
process.exitCode = count.other > 0 ? 1 : 0;

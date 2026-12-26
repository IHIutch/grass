// How long compiles take where this runs, in milliseconds.
import {memory} from './cases.mjs';

const median = all => all.toSorted((a, b) => a - b)[all.length >> 1];

/** The first compile, and the median of the later ones. */
export async function times(run, most = 40, longest = 4000) {
  const [all, start] = [[], performance.now()];
  for (let i = 0; i < 3 || (i < most && performance.now() - start < longest); i++) {
    const from = performance.now();
    await run();
    all.push(performance.now() - from);
  }
  return `${median(all.slice(1)).toFixed(1)} ms, the first ${all[0].toFixed(0)} ms`;
}

/** `projects` has files and a text by name. */
export async function allTimes(sass, projects) {
  const result = {};
  for (const [name, {files, entry}] of Object.entries(projects)) {
    const options = later => ({importers: [memory(files, later)], logger: sass.Logger.silent});
    const run = (compile, later) => times(() => compile(entry, options(later)));
    result[name] = await run(sass.compileString);
    result[`${name}, compileStringAsync`] = await run(sass.compileStringAsync);
    result[`${name} with promises`] = await run(sass.compileStringAsync, () => undefined);
  }
  return result;
}

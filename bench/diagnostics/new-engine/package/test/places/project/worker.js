import * as sass from 'sass';
import {checks, results} from './cases.mjs';
import projects from './files.json';
import {allTimes} from './times.mjs';

const first = sass.compileString('a { b: 1px + 3px; }').css;
onmessage = async ({data}) => {
  if (data === 'over') delete WebAssembly.Suspending;
  const jspi = typeof WebAssembly.Suspending === 'function';
  try {
    if (data === 'times') postMessage({jspi, times: await allTimes(sass, projects)});
    else postMessage({jspi, first, results: await results(sass, projects.USWDS), wrong: data ? await checks(sass, projects.USWDS) : []});
  } catch (error) {
    postMessage({error: String(error.stack ?? error)});
  }
};

import * as sass from 'sass';
import {checks, memory, results} from './cases.mjs';
import projects from './files.json';

export default {
  async fetch(request) {
    const {pathname} = new URL(request.url);
    const project = projects[pathname.slice(1)];
    if (project) {
      const options = {importers: [memory(project.files)], logger: sass.Logger.silent};
      return new Response(sass.compileString(project.entry, options).css);
    }
    const jspi = typeof WebAssembly.Suspending === 'function';
    const wrong = pathname === '/ours' ? await checks(sass, projects.USWDS) : [];
    return Response.json({jspi, results: await results(sass, projects.USWDS), wrong});
  },
};

// The projects of the corpus as files in memory.
import fs from 'node:fs';
import path from 'node:path';

/** The Sass files of a directory, by path. */
function read(directory) {
  const names = fs.readdirSync(directory, {recursive: true}).filter(name => /\.(scss|sass|css)$/.test(name) && !name.includes('node_modules'));
  return Object.fromEntries(names.map(name => [name, fs.readFileSync(path.join(directory, name), 'utf8')]));
}

export const projects = corpus => ({
  Bootstrap: {files: read(path.join(corpus, 'bootstrap/scss')), entry: '@import "bootstrap";'},
  Bulma: {files: read(path.join(corpus, 'bulma')), entry: '@use "bulma";'},
  USWDS: {
    files: read(path.join(corpus, 'uswds/packages')),
    entry: '@use "uswds-core" with ($theme-show-compile-warnings: false, $theme-show-notifications: false); @forward "uswds";',
  },
});

// The small project that the build tools compile: Bootstrap from node_modules
// with the old `@import`, own files with `@use`, and edits like those of
// someone who works on it.
import fs from 'node:fs';
import path from 'node:path';

const settings = brand => `$brand: ${brand};\n$gap: 1.5rem;\n`;
const cards = (radius, more = '') => `@use "settings" as *;

@mixin card($pad: $gap) {
  padding: $pad;
  border-radius: ${radius};
}

.tile {
  @include card;
  color: $brand;
  background: url("./tile.svg");
}
${more}`;
const buttons = (more = '') => `@use "settings" as *;

.action {
  padding: $gap * 0.5 $gap;
  background: $brand;
  &:hover { color: rgba($brand, 0.5); }
}
${more}`;
const main = (use = '', own = '') => `@use "theme/settings";
@use "theme/buttons";
@use "theme/cards";
${use}
$primary: settings.$brand;
@import "bootstrap/scss/bootstrap";

.app {
  margin: settings.$gap;
  @extend .container;
${own}}
`;

export const start = {
  'src/main.scss': main(),
  'src/theme/_settings.scss': settings('#6610f2'),
  'src/theme/_buttons.scss': buttons(),
  'src/theme/_cards.scss': cards('4px'),
  'src/theme/tile.svg': '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>\n',
};

/** Each edit: what someone does, and the files that it changes. */
export const edits = [
  ['a variable', {'src/theme/_settings.scss': settings('#d63384')}],
  ['a value in a mixin', {'src/theme/_cards.scss': cards('8px')}],
  ['a new rule', {'src/theme/_buttons.scss': buttons('.action-wide { width: 100%; }\n')}],
  ['a rule in the entry', {'src/main.scss': main('', '  color: red;\n')}],
  [
    'a new file',
    {
      'src/theme/_badges.scss': '@use "settings" as *;\n.badge-new { color: $brand; }\n',
      'src/main.scss': main('@use "theme/badges";', '  color: red;\n'),
    },
  ],
  ['an error', {'src/theme/_cards.scss': cards('8px', '.wrong { width: $missing; }\n')}],
  ['its repair', {'src/theme/_cards.scss': cards('8px', '.right { width: $gap; }\n')}],
  ['a syntax error', {'src/theme/_buttons.scss': buttons('.action-wide { width: 100%;\n')}],
  ['its repair', {'src/theme/_buttons.scss': buttons()}],
  ['a warning', {'src/theme/_buttons.scss': buttons('@warn "careful";\n@debug "seen";\n')}],
  ['a file gone', {'src/theme/_badges.scss': null, 'src/main.scss': main()}],
  ['back to the start', start],
];

export function write(root, files) {
  // A partial first, so that whoever loads it finds it.
  const names = Object.keys(files).sort((a, b) => b.length - a.length);
  for (const name of names.filter(name => files[name] !== null)) {
    fs.mkdirSync(path.dirname(path.join(root, name)), {recursive: true});
    fs.writeFileSync(path.join(root, name), files[name]);
  }
  for (const name of names.filter(name => files[name] === null)) fs.rmSync(path.join(root, name));
}

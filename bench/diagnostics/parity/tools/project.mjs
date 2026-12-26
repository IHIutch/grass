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

const own = (rule = '', size = 24) => `@use "theme/settings";
@use "pkg:bootstrap/scss/bootstrap" with ($primary: settings.$brand);

.own {
  width: to-rem(${size});
  border-color: faded(settings.$brand, 1, 2);
${rule}}
`;
/** The same project if it loads Bootstrap as a package and calls functions of its `vite.config.js`. */
export const withFunctions = {
  start: {...start, 'src/main.scss': own()},
  edits: [
    ['a rule', {'src/main.scss': own('  color: red;\n')}],
    ['an argument of a function', {'src/main.scss': own('  color: red;\n', 40)}],
    ['an argument that makes it throw', {'src/main.scss': own('  color: red;\n', -8)}],
    ['its repair', {'src/main.scss': own()}],
  ],
  config: name => `import * as sass from '${name}';
export const functions = {
  'to-rem($pixels)': ([pixels]) => {
    const {value} = pixels.assertNumber('pixels');
    if (value < 0) throw new Error(\`\${value} is no size\`);
    return new sass.SassNumber(value / 16, 'rem');
  },
  'faded($color, $steps...)': async ([color, steps]) => color.change({alpha: 1 / (1 + steps.asList.size), space: color.space}),
};
export const importers = [new sass.NodePackageImporter()];
`,
};

const vue = `<template><p class="one two">x</p></template>
<style lang="scss" scoped>
@use "theme/settings" as *;
.one { color: $brand; }
</style>
<style lang="scss" scoped>
@use "theme/settings" as *;
.two { margin: $gap; }
</style>
`;

/** What Vite needs next to the stylesheets. */
export const vite = (port, maps) => ({
  'index.html':
    '<link rel="stylesheet" href="/src/main.scss"><div id="app"></div><script type="module" src="/src/main.js"></script>\n',
  'src/main.js':
    "import './main.scss';\nimport {createApp} from 'vue';\nimport App from './App.vue';\ncreateApp(App).mount('#app');\n",
  'src/App.vue': vue,
  'vite.config.js': `import vue from '@vitejs/plugin-vue';
export default {
  plugins: [vue()],
  server: {host: '127.0.0.1', port: ${port}, strictPort: true},
  css: {
    devSourcemap: ${maps},
    preprocessorOptions: {scss: {loadPaths: ['src'], quietDeps: true, silenceDeprecations: ['import']}},
  },
};
`,
});

export function write(root, files) {
  // A partial first, so that whoever loads it finds it.
  const names = Object.keys(files).sort((a, b) => b.length - a.length);
  for (const name of names.filter(name => files[name] !== null)) {
    fs.mkdirSync(path.dirname(path.join(root, name)), {recursive: true});
    fs.writeFileSync(path.join(root, name), files[name]);
  }
  for (const name of names.filter(name => files[name] === null)) fs.rmSync(path.join(root, name));
}

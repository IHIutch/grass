// The same for `import`.
import './lib/node.cjs';
import sass from './lib/api.cjs';
export * from './lib/api.mjs';

let isSaid = false;
/** Dart Sass has a default export too, which it advises against. */
export default new Proxy(sass, {
  get(all, name) {
    if (!isSaid && typeof name === 'string') {
      isSaid = true;
      console.error(
        "`import sass from 'sass'` is deprecated.\nPlease use `import * as sass from 'sass'` instead.",
      );
    }
    return all[name];
  },
});

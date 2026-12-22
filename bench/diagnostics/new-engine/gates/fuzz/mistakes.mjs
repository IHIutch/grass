// Stylesheets of the other areas with one mistake in them, for the texts and
// positions of errors.
import {extendModules, extendOneFile} from './extend.mjs';
import {features, syntax} from './features.mjs';
import {nest} from './nest.mjs';
import {globals, loops, scopes} from './state.mjs';
import {colors, numbers} from './values.mjs';

const makers = [features, features, syntax, nest, scopes, globals, loops, colors, numbers, extendModules, extendOneFile];
const extra = ['{', '}', '(', ')', ';', ':', ',', '$', '@', '#{', '"', "'", '!', '.', '&', '%', '+', '/', '*', '1', '1px',
  'a', '\n', ' ', '...', '$x', '@if', '@else', '@return', '@extend .q;', '@error "e";', '@include nope;', 'nope.$x', '\\',
  '//', '/*', '@import', '@use "q";', 'null', '()', '(a: b)', '1em*1s', '@media', '@content', '~', '--', '=', '>'];

export function mistakes(random) {
  const {below, pick} = random;
  const files = pick(makers)(random);
  const name = pick(Object.keys(files));
  const tokens = files[name].split(/([$@.%#]?[\w-]+|\s+|[^\w\s])/).filter(t => t);
  if (!tokens.length) return files;
  const at = below(tokens.length);
  switch (below(5)) {
    case 0: tokens.splice(at, 1); break;
    case 1: tokens.splice(at, 0, tokens[at]); break;
    case 2: tokens.splice(at, 0, pick(extra)); break;
    case 3: tokens[at] = pick(extra); break;
    default: tokens[at] = pick(tokens);
  }
  return {...files, [name]: tokens.join('')};
}

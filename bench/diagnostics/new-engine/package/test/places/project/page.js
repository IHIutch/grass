import * as sass from 'sass';

// The page itself compiles at once, before anything else could load.
const {css} = sass.compileString('a { b: 1px + 2px; }');
// Since the browser started to load the page.
const ready = performance.now();
const worker = new Worker(new URL('./worker.js', import.meta.url), {type: 'module'});
worker.onmessage = ({data}) => (globalThis.result = {css, ready, ...data});
worker.onerror = event => (globalThis.result = {error: event.message ?? 'the worker does not load'});
worker.postMessage(location.hash.slice(1));

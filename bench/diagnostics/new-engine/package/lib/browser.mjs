// Loads the WebAssembly in a browser. Nobody has to wait for it: a compile that comes
// before it is there loads it itself.
import web from './web.cjs';

const url = new URL('../engine.wasm', import.meta.url);
let engine;
let loading;

async function load() {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} can't be loaded: ${response.status} ${response.statusText}`);
  return (engine = await WebAssembly.compile(await response.arrayBuffer()));
}

function loadNow() {
  const request = new XMLHttpRequest();
  request.open('GET', url, false);
  // A page can't get bytes this way, only characters. These stand for one byte each.
  request.overrideMimeType('text/plain; charset=x-user-defined');
  request.send();
  if (request.status !== 200) throw new Error(`${url} can't be loaded: ${request.status} ${request.statusText}`);
  return new WebAssembly.Module(Uint8Array.from(request.responseText, character => character.charCodeAt(0)));
}

const later = () => (loading ??= load().finally(() => (loading = undefined)));
web({now: () => (engine ??= loadNow()), later: async () => engine ?? later()});
// So that a compile rarely has to wait. If this fails, the compile says why.
later().catch(() => {});

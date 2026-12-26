// In a Cloudflare Worker, only an `import` can load WebAssembly, and gives a
// `WebAssembly.Module`.
import engine from '../engine.wasm';
import web from './web.cjs';

web({now: () => engine, later: async () => engine});

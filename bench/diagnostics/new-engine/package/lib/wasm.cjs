// Runs compiles in WebAssembly. native/src/wasm.rs is the other side.
const {ask} = require('./answers.cjs');

const [encoder, decoder] = [new TextEncoder(), new TextDecoder()];

/** JSON can't hold some numbers, nor half of a character. */
function writable(_, value) {
  if (typeof value === 'string') return value.toWellFormed?.() ?? value;
  if (typeof value !== 'number' || (Number.isFinite(value) && !Object.is(value, -0))) return value;
  return [Object.is(value, -0) ? '-0' : String(value)];
}
const written = part => (Array.isArray(part) ? Number(part[0]) : part);

// Where the random numbers of an instance start.
const randomSeed = () => Math.random() * 2 ** 16;

/** WebAssembly that runs one compile after the other. */
class Instance {
  #exports;
  #compile;
  #ask;
  #done;
  /** With `canWait`, `run` gives a promise, and so may its `ask`. */
  constructor(engine, canWait, seed = randomSeed()) {
    const host = {
      ask: (at, length) => {
        const question = this.#read(at, length);
        question.values &&= question.values.map(written);
        const given = this.#ask(question);
        return given instanceof Promise ? given.then(given => this.#write(given)) : this.#write(given);
      },
      done: (at, length) => (this.#done = this.#read(at, length)),
    };
    if (canWait) host.ask = new WebAssembly.Suspending(host.ask);
    this.#exports = new WebAssembly.Instance(engine, {host}).exports;
    const {compile, vary} = this.#exports;
    this.#compile = canWait ? WebAssembly.promising(compile) : compile;
    vary(seed);
  }
  #read(at, length) {
    return JSON.parse(decoder.decode(new Uint8Array(this.#exports.memory.buffer, at, length)));
  }
  #write(value) {
    const text = encoder.encode(JSON.stringify(value, writable));
    const at = this.#exports.space(text.length);
    new Uint8Array(this.#exports.memory.buffer, at).set(text);
  }
  run({settings, text, syntax}, ask) {
    this.#ask = ask;
    this.#write([settings, text, syntax]);
    return this.#compile()?.then(() => this.#done) ?? this.#done;
  }
}

/** An answer as the other side takes it. */
const listed = (...values) => [...values, ...Array(7 - values.length)];

/** Asks, and returns the answer or a promise for it. */
function answerTo(compile, question) {
  let given;
  const later = new Promise(resolve => ask(compile, question, (...values) => resolve((given = listed(...values)))));
  return given ?? later;
}

// What someone gets after a bug in the engine, or if a stylesheet needs more
// stack than there is. That instance is lost, and the next compile gets another.
const crashed = {failed: 'The compiler crashed.', said: [], loaded: []};

/** `engine` gives the `WebAssembly.Module`, `now()` or `later()`. */
module.exports = engine => {
  // One that has nothing to do, for each kind.
  const idle = new Map();
  const take = (module, canWait) => {
    const instance = idle.get(canWait);
    idle.delete(canWait);
    return instance ?? new Instance(module, canWait);
  };

  function runSync(compile) {
    const instance = take(engine.now(), false);
    try {
      const done = instance.run(compile, question => answerTo(compile, question));
      idle.set(false, instance);
      return done;
    } catch {
      return crashed;
    }
  }

  /** While a compile waits for a promise, the browser keeps its stack. */
  async function runAndWait(compile, module) {
    const instance = take(module, true);
    const done = await instance.run(compile, question => answerTo(compile, question));
    idle.set(true, instance);
    return done;
  }

  async function runAsync(compile) {
    const module = await engine.later();
    return runAndWait(compile, module).catch(() => crashed);
  }

  return {runSync, runAsync};
};

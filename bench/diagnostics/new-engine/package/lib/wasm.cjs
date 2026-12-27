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
  /** With `canWait`, `run` gives a promise, and so may its `ask`. `disk` is that of Node.js. */
  constructor(engine, disk, canWait, seed = randomSeed()) {
    const host = {
      disk: (at, length) => this.#write(disk.answer(...this.#read(at, length))),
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
    vary(seed, disk?.isWindows, disk?.isBlind);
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

/** The same for the same question. */
const keyOf = ({kind, number, url, fromImport, containing}) =>
  JSON.stringify(kind === 'load' ? [kind, url] : [kind, number, url, fromImport, containing]);

// What someone gets after a bug in the engine, or if a stylesheet needs more
// stack than there is. That instance is lost, and the next compile gets another.
const crashed = {failed: 'The compiler crashed.', said: [], loaded: [], missed: []};

// Compiles that follow each other share nothing yet.
class Sessions {
  close() {}
}

/** `engine` gives the `WebAssembly.Module`, `now()` or `later()`. For `disk` see disk.cjs. */
module.exports = (engine, disk) => {
  // One that has nothing to do, for each kind.
  const idle = new Map();
  const take = (module, canWait) => {
    const instance = idle.get(canWait);
    idle.delete(canWait);
    return instance ?? new Instance(module, disk, canWait);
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

  /**
   * For browsers that can't do that. What is a promise yet counts as an empty file, so
   * that the compile goes on and asks for more. Then it starts over with all answers so
   * far, until none is missing. As a new instance with the same seed has the same random
   * numbers, it asks the same again.
   */
  async function runAgain(compile, module) {
    const seed = randomSeed();
    const answers = new Map();
    /** The answer or a promise for it. What was found is loaded next, so it asks for that at once. */
    const find = (key, question) => {
      if (answers.has(key)) return answers.get(key);
      const given = answerTo(compile, question);
      answers.set(key, given);
      if (!(given instanceof Promise)) return given;
      const settle = async given => {
        answers.set(key, given);
        const next = {...question, kind: 'load', url: given[1]};
        if (question.kind !== 'canonicalize' || !next.url || next.url === compile.settings.url) return;
        await find(`${keyOf(next)} 1`, next);
      };
      const later = given.then(settle);
      answers.set(key, later);
      return later;
    };
    for (;;) {
      const missing = [];
      const times = new Map();
      const done = new Instance(module, disk, false, seed).run(compile, question => {
        const isCall = question.kind === 'call';
        // Without all files, a function could get the wrong values.
        if (isCall && missing.length > 0) return listed('not yet');
        if (question.url.startsWith('missing:')) return listed(undefined, '');
        // An importer that looks at the containing URL can get the same question again.
        const same = isCall ? 'call' : keyOf(question);
        times.set(same, (times.get(same) ?? 0) + 1);
        const given = find(`${same} ${times.get(same)}`, question);
        if (!(given instanceof Promise)) return given;
        missing.push(given);
        if (isCall) return listed('not yet');
        return listed(undefined, question.kind === 'load' ? '' : `missing:${missing.length}`);
      });
      if (missing.length === 0) return done;
      await missing[0];
      // Others may be there at the same time.
      await Promise.race([Promise.all(missing), new Promise(resolve => setTimeout(resolve))]);
    }
  }

  async function runAsync(compile) {
    const module = await engine.later();
    const run = typeof WebAssembly.Suspending === 'function' ? runAndWait : runAgain;
    return run(compile, module).catch(() => crashed);
  }

  return {runSync, runAsync, Sessions};
};

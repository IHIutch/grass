// Runs compiles on threads of the native half.
const {AsyncResource} = require('node:async_hooks');
const {availableParallelism} = require('node:os');
const {Thread} = require('../engine.node');
const {ask} = require('./answers.cjs');

/** Compiles while JavaScript waits. */
function runSync(compile) {
  const thread = new Thread(compile.settings, false);
  const answer = (...values) => thread.answer(...values);
  thread.start(compile.text, compile.syntax);
  for (;;) {
    const event = thread.wait();
    if (event.kind === undefined) return thread.close(), event;
    ask(compile, event, answer);
  }
}

// How many compiles use a processor, not counting those that wait for a promise.
// More than there are processors would only take memory.
let working = 0;
const most = availableParallelism();
const queue = [];
// Node.js ends when nothing is left to do. A thread doesn't count, so this does
// while one works. An importer that never answers can't keep the program alive.
const alive = setInterval(() => {}, 2 ** 31 - 1).unref();

function work(more) {
  working += more;
  while (working < most && queue.length > 0) {
    working++;
    queue.shift()();
  }
  if (working > 0) alive.ref();
  else alive.unref();
}

/** Compiles while JavaScript goes on. */
function runAsync(compile) {
  return new Promise((resolve, reject) => {
    // Importers run where the compile was asked for, as other callbacks do.
    const scope = new AsyncResource('Sass');
    const begin = () => {
      let thread;
      const answer = (...values) => {
        if (isWaiting) work(1);
        isWaiting = false;
        thread.answer(...values);
      };
      let isWaiting = false;
      const tell = event => {
        if (event.kind === undefined) {
          thread.close();
          resolve(event);
          return work(-1);
        }
        let isAnswered = false;
        scope.runInAsyncScope(ask, null, compile, event, (...values) => {
          isAnswered = true;
          answer(...values);
        });
        if (isAnswered) return;
        isWaiting = true;
        work(-1);
      };
      try {
        thread = new Thread(compile.settings, false, tell);
        thread.start(compile.text, compile.syntax);
      } catch (error) {
        reject(error);
        work(-1);
      }
    };
    queue.push(begin);
    work(0);
  });
}

module.exports = {runSync, runAsync};

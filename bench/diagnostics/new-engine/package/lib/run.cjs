// Runs compiles on threads of the native half.
const {AsyncResource} = require('node:async_hooks');
const {availableParallelism} = require('node:os');
const {ask} = require('./answers.cjs');
const {Sessions, open} = require('./sessions.cjs');

const begin = (compile, sessions) => sessions?.take(compile) ?? open(compile, false);

/** What a thread was opened for is done. */
function end(session, sessions, done) {
  session.slot.tell = undefined;
  if (session.isKept) sessions.give(session, done);
  else session.thread.close();
}

/** Compiles while JavaScript waits. */
function runSync(compile, sessions) {
  const session = begin(compile, sessions);
  const {thread} = session;
  const answer = (...values) => thread.answer(...values);
  thread.start(compile.text, compile.syntax);
  for (;;) {
    const event = thread.wait();
    if (event.kind === undefined) return end(session, sessions, event), event;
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
function runAsync(compile, sessions) {
  return new Promise((resolve, reject) => {
    // Importers run where the compile was asked for, as other callbacks do.
    const scope = new AsyncResource('Sass');
    let session;
    const tell = event => {
      if (event.kind === undefined) {
        end(session, sessions, event);
        resolve(event);
        return work(-1);
      }
      let isAnswered = false;
      let isWaiting = false;
      scope.runInAsyncScope(ask, null, compile, event, (...values) => {
        isAnswered = true;
        if (isWaiting) work(1);
        session.thread.answer(...values);
      });
      if (isAnswered) return;
      isWaiting = true;
      work(-1);
    };
    queue.push(() => {
      try {
        session = begin(compile, sessions);
        session.slot.tell = tell;
        session.thread.start(compile.text, compile.syntax);
      } catch (error) {
        reject(error);
        work(-1);
      }
    });
    work(0);
  });
}

module.exports = {runSync, runAsync, Sessions};

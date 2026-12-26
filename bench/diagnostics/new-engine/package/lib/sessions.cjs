// Threads that a compiler keeps, each with what its last compile did.
const {Thread, tidy} = require('../engine.node');

// How many megabytes the sessions of a compiler may take together. One takes
// about 1 MB and 20 times the size of its files and its CSS, so this is enough for
// 30 entries with all of Bootstrap, or for 200 small ones.
const most = 256;
const megabytes = done => 1 + (20 * done.size) / 2 ** 20;
// How many earlier texts of an entry to know that got no session.
const mostSeen = 8;

/** A thread, and what gets its events while it works. */
function open(compile, isKept) {
  const slot = {tell: undefined};
  // The thread keeps this function, which must not lead back to it.
  const tell = compile.isSync ? undefined : event => slot.tell(event);
  return {thread: new Thread(compile.settings, isKept, tell), slot, isKept, isBusy: true, text: '', used: 0, size: 0};
}

/** Whether more than half of the lines of two texts is in both. */
function isAlike(a, b) {
  if (a === b) return true;
  const [ours, theirs] = [a.split('\n'), b.split('\n')];
  const left = new Map();
  for (const line of ours) left.set(line, (left.get(line) ?? 0) + 1);
  const shared = theirs.filter(line => left.get(line) > 0 && left.set(line, left.get(line) - 1));
  return shared.length > Math.max(ours.length, theirs.length) / 2;
}

/**
 * Nothing says that a compile follows another one, so this is a guess: that all
 * settings are the same, and the text of the entry is like that of the last one.
 * A wrong guess takes time, but changes nothing: every compile loads all files
 * again and compares them.
 */
class Sessions {
  // By the settings: the sessions, and the texts of compiles that had none.
  #entries = new Map();
  #clock = 0;
  #isClosed = false;

  /** A session that has nothing else to do, or nothing if this compile gets none. */
  take(compile) {
    const key = JSON.stringify(compile.settings);
    const text = compile.text ?? '';
    const entry = this.#entries.get(key) ?? {seen: [], sessions: []};
    this.#entries.set(key, entry);
    const alike = entry.sessions.filter(session => isAlike(session.text, text));
    let session = alike.find(session => !session.isBusy);
    if (!session) {
      const at = entry.seen.findIndex(seen => isAlike(seen, text));
      if (alike.length === 0 && at < 0) {
        // Most entries are compiled once, and what a session remembers takes time.
        entry.seen.push(text);
        entry.seen.splice(0, entry.seen.length - mostSeen);
        return undefined;
      }
      // Build tools compile an entry twice at the same time. More are no edits.
      if (alike.length >= 2) return undefined;
      if (at >= 0) entry.seen.splice(at, 1);
      session = open(compile, true);
      entry.sessions.push(session);
    }
    return Object.assign(session, {text, isBusy: true, used: ++this.#clock});
  }

  /** A compile of a session is done. Ends those that were used least recently. */
  give(session, done) {
    session.isBusy = false;
    session.size = megabytes(done);
    if (done.crashed || this.#isClosed) this.#end(session);
    const all = [...this.#entries.values()].flatMap(({sessions}) => sessions);
    let size = all.reduce((sum, one) => sum + one.size, 0);
    if (size <= most) return;
    for (const one of all.filter(one => !one.isBusy).sort((a, b) => a.used - b.used)) {
      if (size <= most) return;
      size -= one.size;
      this.#end(one);
    }
  }
  #end(session) {
    session.thread.close();
    for (const entry of this.#entries.values()) entry.sessions = entry.sessions.filter(one => one !== session);
  }

  /** Ends all sessions, those that still work once they are done. */
  close() {
    this.#isClosed = true;
    const idle = [...this.#entries.values()].flatMap(({sessions}) => sessions.filter(one => !one.isBusy));
    idle.forEach(session => this.#end(session));
    // The allocator gives memory back when a second has passed, but only if something happens then.
    if (idle.length > 0) setTimeout(tidy, 1500).unref();
  }
}

module.exports = {Sessions, open};

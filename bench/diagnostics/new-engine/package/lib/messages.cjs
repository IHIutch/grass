// Errors and warnings as JavaScript sees them.
const {deprecations} = require('./deprecations.cjs');
const platform = require('./platform.cjs');

const spanOf = span => (span ? {...span, url: span.url ? new URL(span.url) : null} : undefined);

/** What is wrong with a stylesheet. */
class Exception extends Error {
  #error;
  #span;
  /** `thrown` is the last error of an importer or a function. */
  constructor(error, thrown) {
    super(error.text.replace(/^Error: /, ''));
    this.#error = error;
    const calls = thrown?.message === error.message ? thrown.stack.indexOf('\n    at') : -1;
    if (calls >= 0) this.stack = `Error: ${this.message}${thrown.stack.slice(calls)}`;
  }
  get sassMessage() {
    return this.#error.message;
  }
  get sassStack() {
    return this.#error.stack;
  }
  get span() {
    return (this.#span ??= spanOf(this.#error.span));
  }
  toString() {
    return this.message;
  }
}

const Logger = {silent: {warn() {}, debug() {}}};

/** Passes on what a compile said. Without a function for it, it is printed. */
function say(said, logger) {
  for (const {debug, deprecation, message, text, span, stack} of said) {
    if (debug) {
      if (logger?.debug) logger.debug(message, {span: spanOf(span)});
      else platform.print(text);
    } else if (logger?.warn) {
      const type = {deprecation: deprecation != null, deprecationType: deprecations[deprecation] ?? null};
      logger.warn(message, {...type, span: spanOf(span), stack: stack ?? 'null'});
    } else {
      platform.print(text);
    }
  }
}

module.exports = {Exception, Logger, say};

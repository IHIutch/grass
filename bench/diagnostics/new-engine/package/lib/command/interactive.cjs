// Evaluates line by line. Each line is compiled with the `@use` rules and the
// variables of those before it.
const readline = require('node:readline');
const {prepare} = require('./compile.cjs');
const platform = require('../platform.cjs');

const prompt = '>> ';

/** Points at what is wrong in the line that was typed last. */
function pointAt(line, {message, span}, isColored) {
  const isLater = span.start.line > 1;
  const start = isLater ? line.length : span.start.column;
  const space = ' '.repeat(prompt.length + start);
  const arrows = '^'.repeat(isLater ? 1 : Math.max(1, span.end.offset - span.start.offset));
  if (!isColored) return `${space}${arrows}\nError: ${message}`;
  const again = start < line.length ? `\x1b[1F\x1b[${space.length}C${span.text}\n` : '';
  return `\x1b[31m${again}${space}${arrows}\n\x1b[0mError: ${message}`;
}

/** The line is the second one of what is compiled, but the first one for who typed it. */
function asTyped({text, span}, line) {
  const inExcerpt = span?.url ? text : text.replace(/^((?:\x1b\[34m)?)2 (?=[│|])/gm, '$11 ');
  return inExcerpt.replace(/^( +- )2:/gm, '$11:').replace(`${line};`, line);
}

async function interact(options) {
  options.checkInteractive();
  const {isTTY} = process.stdin;
  const input = readline.createInterface({input: process.stdin, output: isTTY ? process.stdout : undefined, prompt});
  // What was declared so far, on one line, and what other files said about it.
  let [declared, hasWarned] = ['', false];
  const heard = new Set();
  const keyOf = ({message, span}) => JSON.stringify([message, span]);

  async function evaluate(line) {
    if (/^@(?!use\b)/.test(line)) return `${' '.repeat(4)}^\nError: Expected "use".`;
    const [variable] = /^\$[\w\x80-\uffff-]+(?=\s*:)/.exec(line) ?? [];
    const isDeclaration = line.startsWith('@') || variable !== undefined;
    const statement = `${line}${line.includes('//') ? '\n' : ''};`;
    // Shows a value as Sass does if it is in a list, and one like `1/2` only without parentheses.
    const show = value => `@debug [\n${value}\n,];@debug [(\n${value}\n) null]`;
    const text = declared + (isDeclaration ? `\n${statement}\n${variable ? show(variable) : ''}` : show(line));
    const {compile} = prepare({...options, quiet: false}, {text});
    const {error, failed, said} = await platform.runAsync(compile);
    const end = said.findIndex(({debug, span}) => debug && !span.url);
    const isNew = one => (one.span && !one.span.url ? one.span.start.line === 1 : !heard.has(keyOf(one)));
    const news = said.slice(0, end < 0 ? undefined : end).filter(isNew);
    hasWarned ||= news.length > 0 && !options.quiet;
    if (!options.quiet) news.forEach(one => process.stderr.write(`${asTyped(one, line)}\n`));
    if (failed != null) return `Error: ${failed}`;
    if (error) return error.span.url || hasWarned ? asTyped(error, line) : pointAt(line, error, options.color);
    if (isDeclaration) declared += statement;
    if (isDeclaration) news.forEach(one => heard.add(keyOf(one)));
    const [, slashed] = /^\[([\d.][^\s"'(]*\/[^\s"'(]+),\]$/.exec(said[end]?.message) ?? [];
    return slashed ?? (said[end] && said.at(-1).message.slice(1, -' null]'.length));
  }

  if (isTTY) input.prompt();
  for await (const line of input) {
    if (!isTTY) console.log(prompt + line);
    const result = line.trim() === '' ? undefined : await evaluate(line);
    if (result !== undefined) console.log(result);
    if (isTTY) input.prompt();
  }
}

module.exports = {interact};

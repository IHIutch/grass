// Writes what Dart Sass 1.109.0 answers into the archives of `cases/`: the
// CSS or the error of every stylesheet named input.scss, input.sass or
// input.css, and what it warns about. The other files are there to be loaded.
// The CSS is compressed if the name of the directory ends with that. A file
// named options has a line for each option: terse, quietDeps, alertColor, or
// silenceDeprecations or fatalDeprecations with names.
// usage: answer.mjs [cases/NAME.hrx ...]
import {execSync} from 'node:child_process';
import {createRequire} from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const folder = fileURLToPath(new URL('../cases', import.meta.url));
const archives = process.argv.length > 2 ? process.argv.slice(2).map(name => path.resolve(name)) : fs.readdirSync(folder).map(name => path.join(folder, name));
const directory = execSync(`npx -y -p sass@1.109.0 -c 'dirname "$(realpath "$(which sass)")"' 2> /dev/null`, {encoding: 'utf8'}).trim();
const sass = createRequire(import.meta.url)(directory);
const temporary = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cases-')));
let said = '';
console.error = text => { said += text + '\n'; };
process.stderr.write = text => { said += text; return true; };

for (const archive of archives) {
  const files = fs.readFileSync(archive, 'utf8').split(/^<===> /m).slice(1).map(part => {
    const end = part.indexOf('\n');
    return [part.slice(0, end), part.slice(end + 1)];
  });
  const options = new Map(files.filter(([name]) => name.endsWith('/options')).map(([name, text]) => {
    const given = text.trim().split('\n').map(line => line.split(' ')).map(([option, ...names]) => [option, names.length ? names : true]);
    return [path.dirname(name), Object.fromEntries(given)];
  }));
  const answers = /\/(output\.css|error|warning)$/;
  let out = '';
  for (const [name, text] of files.filter(([name]) => !answers.test(name))) {
    const file = path.join(temporary, path.basename(archive), name);
    fs.mkdirSync(path.dirname(file), {recursive: true});
    fs.writeFileSync(file, text);
  }
  for (const [name, text] of files.filter(([name]) => !answers.test(name))) {
    out += `<===> ${name}\n${text}`;
    if (!/^input\.(s[ac]ss|css)$/.test(path.basename(name))) continue;
    process.chdir(path.join(temporary, path.basename(archive), path.dirname(name)));
    said = '';
    let answer;
    try {
      const {terse, ...given} = options.get(path.dirname(name)) ?? {};
      const style = path.dirname(name).endsWith('compressed') ? 'compressed' : 'expanded';
      const {css} = sass.compile(path.basename(name), {style, loadPaths: ['.', 'path'], verbose: !terse, alertAscii: true, alertColor: false, ...given});
      answer = ['output.css', css && css + '\n'];
    } catch (e) {
      if (!e.sassMessage) throw e;
      // The functions for selectors draw their errors without `alertAscii`.
      const ascii = {'╷': ',', '│': '|', '╵': "'"};
      answer = ['error', `Error: ${e.message}\n`.replace(/[╷│╵]/g, c => ascii[c])];
    }
    out += `<===> ${path.dirname(name)}/${answer[0]}\n${answer[1]}`;
    if (said) out += `<===> ${path.dirname(name)}/warning\n${said}`;
  }
  fs.writeFileSync(archive, out);
}
fs.rmSync(temporary, {recursive: true});

import * as sass from 'sass';
import {results} from './cases.mjs';
import projects from './files.json' with {type: 'json'};

const {write} = process.stderr;
process.stderr.write = text => console.error(String(text).replace(/\n$/, ''));
const all = await results(sass, projects.USWDS);
process.stderr.write = write;
process.stdout.write(JSON.stringify({results: all}));

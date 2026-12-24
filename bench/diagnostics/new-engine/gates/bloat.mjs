// How much of the engine nothing needs: takes some of the changes that
// cargo-mutants makes, and counts those that no check notices.
// usage: bloat.mjs SEED [COUNT]
// It builds all of them at once in a copy outside the repository, each as
// another body of its function, and picks one with an environment variable. A
// change that costs 2% more instructions on some project counts as noticed.
import { spawn, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const [seed, count = '200'] = process.argv.slice(2)
if (!seed) throw 'usage: bloat.mjs SEED [COUNT]'
const engine = path.resolve(import.meta.dirname, '..')
const cargo = os.homedir() + '/.cargo/bin/cargo'
const run = (command, args, options) => {
  const done = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 2 ** 30, ...options })
  if (done.error) throw done.error
  return done
}
let state = Number(seed)
const random = n => {
  state = (Math.imul(state ^ (state >>> 15), 0x2c1b3c6d) + 0x9e3779b9) >>> 0
  return ((state ^ (state >>> 13)) >>> 0) % n
}

const all = JSON.parse(run(cargo, ['mutants', '--list', '--json', '-p', 'new-engine'], { cwd: engine }).stdout)
const texts = {}
const offset = (file, { line, column }) => {
  const { text, starts } = (texts[file] ??= read(file))
  // Columns count characters.
  return starts[line - 1] + [...text.slice(starts[line - 1], starts[line])].slice(0, column - 1).join('').length
}
function read(file) {
  const text = fs.readFileSync(path.join(engine, file), 'utf8')
  const starts = [0]
  for (let i = 0; i < text.length; i++) if (text[i] === '\n') starts.push(i + 1)
  return { text, starts }
}
// The body is what the first brace after the arguments begins.
const body = ({ file, function: f }) => {
  const [from, to] = [offset(file, f.span.start), offset(file, f.span.end)]
  const text = texts[file].text.slice(from, to)
  const name = text.search(/\bfn\s/)
  let depth = 0
  for (let i = name; i < text.length; i++) {
    if ('(['.includes(text[i])) depth++
    if (')]'.includes(text[i])) depth--
    if (text[i] === '{' && !depth) return { from: from + i, to, constant: /\bconst\s+(unsafe\s+)?$/.test(text.slice(0, name)) }
  }
}

const picked = []
while (picked.length < Number(count) && all.length) {
  const [mutant] = all.splice(random(all.length), 1)
  if (!mutant.function || body(mutant).constant) continue
  picked.push({ ...mutant, ...body(mutant), id: picked.length + 1, start: offset(mutant.file, mutant.span.start), end: offset(mutant.file, mutant.span.end) })
}

const copy = fs.mkdtempSync(path.join(os.tmpdir(), 'bloat-'))
process.on('exit', () => fs.rmSync(copy, { recursive: true, force: true }))
process.on('SIGINT', () => process.exit(1))
for (const name of ['src', 'tests', 'cases', 'harness', 'examples', 'Cargo.toml', 'Cargo.lock']) fs.cpSync(path.join(engine, name), path.join(copy, name), { recursive: true })
const manifest = path.join(copy, 'harness/Cargo.toml')
const grass = path.resolve(engine, '../../../crates/compiler')
fs.writeFileSync(manifest, fs.readFileSync(manifest, 'utf8').replace('../../../../crates/compiler', grass))

// Writes the files with these changes. Returns where each of them is.
function write(mutants) {
  const places = []
  for (const file of new Set(picked.map(m => m.file))) {
    const functions = Map.groupBy(mutants.filter(m => m.file === file), m => m.from)
    const { text } = texts[file]
    let [out, at, line] = ['', 0, 1]
    const add = piece => {
      out += piece
      line += piece.split('\n').length - 1
    }
    for (const [from, group] of [...functions].sort((a, b) => a[0] - b[0])) {
      if (from < at) throw `a function in a function: ${group[0].name}`
      add(text.slice(at, from) + '{ match crate::changed() {\n')
      for (const m of group) {
        const start = line
        add(`${m.id} => ${text.slice(from, m.start)}${m.replacement}${text.slice(m.end, m.to)}\n`)
        places.push({ id: m.id, file, start, end: line })
      }
      add(`_ => ${text.slice(from, group[0].to)} } }`)
      at = group[0].to
    }
    add(text.slice(at))
    if (file === 'src/lib.rs') add(changed)
    fs.writeFileSync(path.join(copy, file), out)
  }
  return places
}
const changed = `
fn changed() -> u32 {
    static CHANGED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *CHANGED.get_or_init(|| std::env::var("CHANGED").map_or(0, |id| id.parse().unwrap()))
}
`
const lib = path.join(copy, 'src/lib.rs')
if (!picked.some(m => m.file === 'src/lib.rs')) fs.appendFileSync(lib, changed)

const settings = { cwd: copy, env: { ...process.env, CARGO_TARGET_DIR: path.join(copy, 'target'), CARGO_INCREMENTAL: '1' } }
let mutants = picked
for (;;) {
  const places = write(mutants)
  const out = run(cargo, ['check', '-q', '-p', 'new-engine', '--profile', 'spec', '--message-format', 'json'], settings).stdout
  const bad = new Set()
  for (const l of out.split('\n').filter(Boolean)) {
    const { message } = JSON.parse(l)
    if (message?.level !== 'error') continue
    const spans = message.spans
    const changedBy = spans => places.filter(p => spans.some(s => p.file === s.file_name && p.start <= s.line_start && s.line_start <= p.end))
    // Of two bodies that do not fit together, it may point at the one that was there.
    const at = changedBy(spans.filter(s => s.is_primary))
    for (const p of at.length ? at : changedBy(spans)) bad.add(p.id)
    if (spans.length && !bad.size) throw message.rendered
  }
  if (!bad.size) break
  mutants = mutants.filter(m => !bad.has(m.id))
}
const build = run(cargo, ['build', '-q', '--profile', 'spec', '-p', 'harness'], settings)
if (build.status) throw build.stderr
const tests = run(cargo, ['test', '-q', '--no-run', '--profile', 'spec', '-p', 'new-engine', '--test', 'engine', '--message-format', 'json'], settings)
const test = tests.stdout.split('\n').filter(Boolean).map(l => JSON.parse(l)).find(m => m.executable && m.target.name === 'engine').executable
const compare = path.join(copy, 'target/spec/compare')

const start = (id, command, args) =>
  new Promise(done => {
    const child = spawn(command, args, { cwd: engine, env: { ...process.env, CHANGED: String(id) }, timeout: 60_000, killSignal: 'SIGKILL' })
    let out = ''
    child.stdout.on('data', d => (out += d))
    child.stderr.resume()
    child.on('close', status => done({ status, out }))
  })
const checks = [
  [compare, ['projects', '--root', 'target/expected', '--a', 'first']],
  [compare, ['spec', '--root', 'target/sass-spec/spec', '--a', 'first']],
  [test, ['-q']],
]
const cost = async id => {
  const { status, out } = await start(id, compare, ['cost', '--root', 'target/expected'])
  return status ? undefined : out.trim().split('\n').flatMap(l => l.split(' ').slice(-2).map(Number))
}
for (const [command, args] of checks) {
  const { status, out } = await start(0, command, args)
  if (status) throw `fails without any change: ${out}`
}
const usual = await cost(0)
const unnoticed = []
const queue = [...mutants]
await Promise.all(
  Array.from({ length: 3 }, async () => {
    next: for (let m; (m = queue.shift()); ) {
      for (const [command, args] of checks) if ((await start(m.id, command, args)).status !== 0) continue next
      const now = await cost(m.id)
      const more = Math.max(...usual.map((n, i) => now[i] / n - 1))
      if (more < 0.02) unnoticed.push({ ...m, more })
    }
  }),
)
for (const m of unnoticed.sort((a, b) => a.id - b.id)) console.log(m.name)
const rate = ((unnoticed.length / mutants.length) * 100).toFixed(1)
console.log(`seed ${seed}: nothing notices ${unnoticed.length} of ${mutants.length} changes that compile, ${rate}% (of ${picked.length} picked)`)

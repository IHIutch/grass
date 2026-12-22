# A Sass engine for speed research

A standalone engine that compiles SCSS to expanded CSS. It doesn't ship. It
covers part of the language and returns an error that starts with `unsupported`
for the rest. Dart Sass 1.101.0 decides what is right.

- Refuse rather than guess. A refusal is fine; wrong CSS never is.
- Use no code from `crates/compiler`, and special-case no project.
- Keep it fast. Bootstrap and Bulma are the measured projects.

## Checks

| Command | What it does |
|---|---|
| `~/.cargo/bin/cargo test -p new-engine` | the engine's own tests |
| `./check.sh` | release build of the comparison tool |
| `./target/release/compare css --root DIR --entry a.scss --a new` | the CSS for one file |
| `./target/release/compare time --root DIR --entry a.scss` | time and instructions |
| `gates/spec.sh SPEC_DIR [path filter] [all]` | sass-spec, case by case |
| `gates/all.sh CORPUS_DIR SPEC_DIR` | every correctness check |

`check.sh` and the gates take a lock shared with other benchmarks, so don't
wrap them in it again.

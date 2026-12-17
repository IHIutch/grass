# Real-world parity results

All 14 projects produced byte-identical CSS to Dart Sass 1.101.0. The native
check compared every addon result to the CLI reference after removing its
final newline.

## Native Node addon

The [2026-12-17 run](https://github.com/IHIutch/grass/actions/runs/50144454762/job/154625246259)
used the shipped `release-napi` profile on Ubuntu 24.04 x64 with Rust 1.97.0
and Node 24.14.0. The [verification script](https://github.com/IHIutch/grass/blob/ffc0c05e6b4e5395a5ee79ca8121f7835e3e9524/.github/workflows/measure-addon-52.yml)
ran the CLI and native legs of `run.mjs`, pointing its hardcoded macOS
filename at the Linux build via a temporary symlink. Each time is the median
of five module-level compile calls after two warmups in a single Node
process. The reference timings include starting and disposing of a compiler
subprocess for each `sass-embedded` 1.100.0 call. Instruction counts and
peak RSS are unavailable for these Node timings.

| Project | Commit | dart-sass (warm, ms) | grass (warm, ms) | speedup |
|---|---|---:|---:|---:|
| bootstrap | b37afd77f69b | 317.1 | 64.7 | 4.9x |
| bulma | 741da22368cd | 835.3 | 221.6 | 3.77x |
| govuk-frontend | d5bc6f61a524 | 167.2 | 28 | 5.97x |
| uswds | 636338773b3c | 3572.5 | 238.6 | 14.97x |
| vuetify | a7590552c48d | 246.6 | 49 | 5.03x |
| quasar | 466aa6a4a155 | 234.5 | 40.9 | 5.73x |
| tabler | 62178f8ef109 | 394.8 | 97.8 | 4.04x |
| adminlte | 1b5a9c4e5326 | 376.9 | 85.2 | 4.42x |
| font-awesome | 70fb2dd154b6 | 112.9 | 13.4 | 8.43x |
| video.js | 1ce2b219f450 | 75.5 | 5.9 | 12.8x |
| minimal-mistakes | 58d9185b2ee1 | 150.3 | 19.1 | 7.87x |
| just-the-docs | 2f985510bc09 | 96.6 | 10.1 | 9.56x |
| mastodon | 95d3b704f61f | 187.7 | 25 | 7.51x |
| grafana | b40e2e8a6c0e | 96 | 8.5 | 11.29x |

### Cost of matching the shipped profile

The same job also compared the previous local `release` build (abort) with
`release-napi` (unwind) in separate long-lived Node processes. Each round
alternated the order of the two builds, discarded two warmup pairs and took
the median of ten measured pairs per build. CSS hashes matched throughout.
The workers measured elapsed time only. Instruction counts and peak RSS
are unavailable for both profiles.

| Project | Round | release (ms) | release-napi (ms) | Change |
|---|---:|---:|---:|---:|
| Bootstrap | 1 | 57.98 | 61.68 | +6.37% |
| Bootstrap | 2 | 57.86 | 61.82 | +6.85% |
| USWDS | 1 | 205.22 | 220.59 | +7.49% |
| USWDS | 2 | 203.28 | 220.28 | +8.36% |

The extra time applies to switching local profiles on these inputs. The
published addon already uses unwinding so a compiler panic can become a
JavaScript exception. The historical timing baseline remains unchanged
because the machine and build profile differ.

## WASM engine

This separate run used Node 24.14.0 on a 10-core machine on 2026-07-14.
Compare each engine only with the reference in its own table.

grass's WASM build produced output byte-identical to dart-sass 1.101.0 on 14 of 14 projects.

| Project | dart-sass (warm, ms) | grass WASM (warm, ms) | speedup |
|---|---:|---:|---:|
| bootstrap | 201.7 | 74 | 2.73x |
| bulma | 526.1 | 291.3 | 1.81x |
| govuk-frontend | 105.8 | 35.7 | 2.96x |
| uswds | 3112.6 | 310 | 10.04x |
| vuetify | 156 | 52.9 | 2.95x |
| quasar | 162.9 | 53.7 | 3.03x |
| tabler | 257.2 | 168.5 | 1.53x |
| adminlte | 240.8 | 96.8 | 2.49x |
| font-awesome | 77.5 | 12.2 | 6.35x |
| video.js | 63 | 6.9 | 9.13x |
| minimal-mistakes | 97.6 | 20.7 | 4.71x |
| just-the-docs | 70.2 | 10.2 | 6.88x |
| mastodon | 116.1 | 25.5 | 4.55x |
| grafana | 66.6 | 8.2 | 8.12x |

The July run measured the shipped `crates/lib/pkg-publish` JS API with
`GRASS_FORCE_WASM=1` and sass-embedded 1.100.0. Both used two warmups and
five measured calls, including the compiler subprocess lifecycle for each
Sass Embedded call. The runner checks that the native binding stays
unloaded and compares WASM output with the Dart Sass 1.101.0 CLI reference.

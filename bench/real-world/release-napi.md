# Native Node benchmark results

All 14 Grass CLI outputs matched the Dart Sass 1.101.0 CLI byte for byte.
The native addon outputs matched after removing the final newline from
the Dart Sass CLI reference.

## Native addon and Sass Embedded

The median project speedup over Sass Embedded was 6.74x, ranging from
3.77x on Bulma to 14.97x on USWDS.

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

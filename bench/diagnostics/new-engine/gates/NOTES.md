# Notes for the README

- Gate 1 `inspect()` check: identical to Grass. Dart Sass 1.101.0 differs from
  both in 17 numbers, because its `inspect()` prints color channels at full
  double precision (`253.79999999999998`) where Grass prints ten decimals
  (`253.8`). Printed as ordinary CSS the same colors match Dart Sass. This is a
  bug in Grass that the new engine copies; the gate compares with Grass.
- Gate 1 took one round of profile and fixes: 2.58x before, 3.3x after.
- Gate 2 (through `helpers`), two runs of 80 rounds: 10.794 / 2.681 ms = 4.03x
  and 10.782 / 2.693 ms = 4.00x. p95 11.01 / 2.76 and 11.18 / 2.83 ms. 141.51 M
  against 30.46 M instructions (4.65x fewer). Peak memory 8.45 against 3.08 MiB.
  CSS identical after every import. It passes with no margin, after five rounds
  of profiling and fixes (2.76x at first).
- Gate 3 (all of Bootstrap), two runs of 60 rounds: 17.090 / 4.011 ms = 4.26x
  and 17.084 / 3.981 ms = 4.29x. p95 17.33 / 4.09 and 18.40 / 4.17 ms. 227.3 M
  against 46.76 M instructions (4.86x fewer). Peak memory 11.31 against
  3.80 MiB. **Misses the 5x target.** CSS identical to Grass and to Dart Sass
  1.101.0 (273,592 bytes). `gates/changes.sh`: 48 of 48 changed settings
  identical to Grass and to Dart Sass. The profile is flat by now: parsing 24%,
  no single source line above 3%.

# Notes for the README

- Gate 1 `inspect()` check: identical to Grass. Dart Sass 1.101.0 differs from
  both in 17 numbers, because its `inspect()` prints color channels at full
  double precision (`253.79999999999998`) where Grass prints ten decimals
  (`253.8`). Printed as ordinary CSS the same colors match Dart Sass. This is a
  bug in Grass that the new engine copies; the gate compares with Grass.
- Gate 1 took one round of profile and fixes: 2.58x before, 3.3x after.

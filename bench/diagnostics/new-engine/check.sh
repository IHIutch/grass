#!/bin/sh
# Builds the comparison tool under the lock shared with other benchmarks.
exec lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build --release -q -p harness

#!/bin/bash
# Every correctness check: whole projects, single settings, sass-spec and the
# tests. usage: all.sh CORPUS_DIR SPEC_DIR
# They use a build that finds overflows too and is made much faster than the one
# for timing.
set -o pipefail
cd "$(dirname "$0")/.." || exit 1
lockf -k /tmp/grass-heavy.lock "$HOME/.cargo/bin/cargo" build -q --profile spec -p harness || exit 1
B=$1/bootstrap/scss
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
fail=0
gates/corpus.sh "$1" "$tmp/corpus" && set -- "$tmp/corpus" "$2" || exit 1
# All projects of projects.txt.
done="Bootstrap Bulma Grafana Tabler Font-Awesome GOV.UK Mastodon USWDS Vuetify Quasar AdminLTE Video.js Reveal.js Minimal-Mistakes Just-the-Docs"
# Prints the last lines of a check, and all that matters if it fails.
report() {
  if wait "$2"; then echo "ok    $1: $(tail -1 "$tmp/$1")"; else echo "FAILS $1"; tail -20 "$tmp/$1"; fail=1; fi
}
# The new engine's CSS for an entry, compared with Dart Sass.
dart() {
  local root=$1 entry=$2; shift 2
  cat "$@" > "$tmp/$entry.in.scss"
  ./target/spec/compare css --root "$root" --entry "$entry" --entry-text "$tmp/$entry.in.scss" --a new > "$tmp/$entry.new" &&
    npx -y sass@1.109.0 -q --no-source-map --load-path="$root" "$tmp/$entry.in.scss" > "$tmp/$entry.dart" &&
    [ -s "$tmp/$entry.dart" ] && cmp "$tmp/$entry.new" "$tmp/$entry.dart" && echo "$(wc -c < "$tmp/$entry.dart" | tr -d ' ') bytes, same as Dart Sass"
}
# Forty settings after the configuration, printed with inspect().
inspect() { mkdir -p "$tmp/inspect"; (tmp=$tmp/inspect; dart "$B" bootstrap.scss gates/1-config.scss gates/1-inspect.scss); }

dart "$B" bootstrap.scss "$B/bootstrap.scss" > "$tmp/Bootstrap" 2>&1 & bootstrap=$!
dart "$1/bulma" bulma.scss "$1/bulma/bulma.scss" > "$tmp/Bulma" 2>&1 & bulma=$!
inspect > "$tmp/inspect-output" 2>&1 & inspected=$!
gates/changes.sh "$B" > "$tmp/settings" 2>&1 & settings=$!
gates/changes.sh "$1/bulma" gates/bulma-changes.txt > "$tmp/Bulma-settings" 2>&1 & bulma_settings=$!
gates/messages.sh "$1" $done > "$tmp/messages" 2>&1 & messages=$!
others() {
  local name folder rest failed=0
  while read -r name folder rest; do
    [ -f "gates/changes/$name.txt" ] || continue
    gates/changes.sh "$1/$folder" "gates/changes/$name.txt" > "$tmp/changes.$name" 2>&1 || { failed=1; grep -v "same as Dart Sass |" "$tmp/changes.$name"; }
  done < gates/projects.txt
  echo "$(cat "$tmp"/changes.* | grep -c "same as Dart Sass |") settings of $(ls "$tmp"/changes.* | wc -l | tr -d ' ') other projects are the same as Dart Sass"
  return $failed
}
others "$1" > "$tmp/other-settings" 2>&1 & other_settings=$!
maps=()
for group in "Bootstrap Font-Awesome Mastodon" "Bulma Tabler USWDS" "Grafana GOV.UK" "Vuetify Quasar" \
  "AdminLTE Video.js Reveal.js Minimal-Mistakes Just-the-Docs"; do
  node gates/maps.mjs "$1" $group > "$tmp/source-maps-${#maps[@]}" 2>&1 & maps+=($!)
done
gates/spec.sh "$2" > "$tmp/sass-spec" 2>&1 & spec=$!
"$HOME/.cargo/bin/cargo" test -p new-engine --test engine 2>&1 | grep "^test \|panicked\|^test result: ok" > "$tmp/tests" & tests=$!
report Bootstrap $bootstrap
report Bulma $bulma
report inspect-output $inspected
report settings $settings
report Bulma-settings $bulma_settings
report other-settings $other_settings
report messages $messages
for i in "${!maps[@]}"; do report "source-maps-$i" "${maps[i]}"; done
report sass-spec $spec && sed 's/^/      /' "$tmp/sass-spec"
report tests $tests
exit $fail

#!/usr/bin/env bash
# Print the root of a benchmark fixture after applying the documented order:
# PERF_FIXTURE_DIR, the real-world corpus cache, fetched pinned trees, then
# the legacy hand-managed tree.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

find_fixture_root() {
  local kind="${1:?fixture kind is required}" root
  local entry
  case "$kind" in
    bulma) entry=bulma.scss ;;
    tabler) entry=core/scss/tabler.scss ;;
    vuetify) entry=packages/vuetify/src/styles/main.sass ;;
    *) entry="" ;;
  esac
  if [ -n "$entry" ]; then
    local -a roots=("$REPO_ROOT/bench/real-world/.cache/$kind" "$REPO_ROOT/bench/fixtures/fetched/$kind")
    if [ -n "${PERF_FIXTURE_DIR:-}" ]; then roots=("$PERF_FIXTURE_DIR"); fi
    for root in "${roots[@]}"; do
      if [ -f "$root/$entry" ]; then
        printf '%s\n' "$root"
        return 0
      fi
    done
    echo "ERROR: missing $kind fixture ($entry). Run bash bench/fixtures/fetch.sh $kind" >&2
    return 2
  fi
  if [ -n "${PERF_FIXTURE_DIR:-}" ]; then
    root="$PERF_FIXTURE_DIR"
    if [ "$kind" = uswds ] && [ -d "$root/packages/uswds" ]; then
      printf '%s\n' "$root"
      return 0
    fi
    if [ "$kind" = bootstrap ] && { [ -f "$root/bootstrap-bench/scss/bootstrap.scss" ] || [ -f "$root/scss/bootstrap.scss" ]; }; then
      printf '%s\n' "$root"
      return 0
    fi
    echo "ERROR: PERF_FIXTURE_DIR=$root has no $kind fixture" >&2
    return 2
  fi

  if [ "$kind" = uswds ] && [ -d "$REPO_ROOT/bench/fixtures/packages/uswds" ]; then
    printf '%s\n' "$REPO_ROOT/bench/fixtures"
    return 0
  fi
  if [ "$kind" = bootstrap ] && [ -f "$REPO_ROOT/bench/fixtures/bootstrap-bench/scss/bootstrap.scss" ]; then
    printf '%s\n' "$REPO_ROOT/bench/fixtures"
    return 0
  fi

  echo "ERROR: $kind fixture is unavailable" >&2
  echo "Run: bash bench/fixtures/fetch.sh $kind" >&2
  return 2
}

# The revision runner exports the pin without touching an existing checkout.
# Do not let a legacy comparison silently compile a different cached tree.
fixture_matches_pin() {
  local root="$1" pin="$2" changes
  [ "$(git -C "$root" rev-parse HEAD)" = "$pin" ] &&
    changes="$(git -C "$root" status --porcelain --untracked-files=normal)" &&
    [ -z "$changes" ]
}

fixture_pin() {
  python3 - "$REPO_ROOT/bench/real-world/manifest.json" "$1" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as manifest:
    projects = json.load(manifest)["projects"]
for project in projects:
    if project["name"] == sys.argv[2]:
        print(project["commit"])
        break
else:
    sys.exit(f"No pinned fixture for {sys.argv[2]}")
PY
}

resolve_fixture_root() {
  local kind="${1:?fixture kind is required}" root pin=""
  if [ -n "${PERF_FIXTURE_DIR:-}" ]; then
    find_fixture_root "$kind"
    return
  fi

  for root in "$REPO_ROOT/bench/real-world/.cache/$kind" "$REPO_ROOT/bench/fixtures/fetched/$kind"; do
    PERF_FIXTURE_DIR="$root" find_fixture_root "$kind" >/dev/null 2>&1 || continue
    if [ -z "$pin" ]; then
      pin="$(fixture_pin "$kind")" || return
    fi
    if fixture_matches_pin "$root" "$pin"; then
      printf '%s\n' "$root"
      return 0
    fi
    echo "Skipping modified or stale $kind fixture at $root" >&2
  done

  # Only hand-managed Bootstrap and USWDS trees have legacy layouts.
  case "$kind" in
    bootstrap|uswds) find_fixture_root "$kind" ;;
    *) echo "ERROR: no usable $kind fixture. Run bash bench/fixtures/fetch.sh $kind" >&2; return 2 ;;
  esac
}

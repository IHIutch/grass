#!/bin/bash
# Runs test/installed.mjs in a container, for a Linux that this computer doesn't have:
#   test/in-linux.sh IMAGE WORK PACKAGE.tgz [--wasm] [CHECK...]
# IMAGE has Node.js, such as `node:26-alpine`. WORK is a folder or a volume for what
# setup.sh fetches, one for each processor and C library. PLATFORM is another processor.
set -e
image=$1 work=$2 packed=$(cd "$(dirname "$3")" && pwd)/$(basename "$3")
shift 3
cd "$(dirname "$0")/../../../.."
docker run --rm ${PLATFORM:+--platform "$PLATFORM"} -v "$PWD:/src:ro" -v "$work:/work" -v "$packed:/packed/$(basename "$packed"):ro" \
  -e PARITY_WORK=/work "$image" sh -ec '
    # Alpine has neither.
    command -v git > /dev/null || apk add -q bash git
    bash /src/diagnostics/parity/setup.sh > /dev/null
    exec node /src/diagnostics/new-engine/package/test/installed.mjs "$@"' - "/packed/$(basename "$packed")" "$@"

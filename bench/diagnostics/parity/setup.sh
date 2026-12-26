#!/bin/bash
# Puts what the checks need into one folder outside of git: sass-spec and the
# type definitions as they were for Dart Sass 1.109.0, and the npm packages.
# usage: setup.sh [WORK_DIR]   (or PARITY_WORK, else ~/.cache/grass-parity)
set -e
work=${1:-${PARITY_WORK:-$HOME/.cache/grass-parity}}
mkdir -p "$work" && cd "$work"
fetch() {
  [ -d "$1/.git" ] && return
  git init -q "$1" && git -C "$1" fetch -q --depth 1 "$2" "$3" && git -C "$1" checkout -q FETCH_HEAD
}
fetch sass-spec https://github.com/sass/sass-spec.git bcf90e2b5364d07ec9e1d92546b2d04df6031133
if [ ! -d sass ]; then
  git clone -q --filter=blob:none --no-checkout https://github.com/sass/sass.git
  git -C sass checkout -q aaa1cfa
fi
install() {
  [ -d "$1/node_modules" ] && return
  mkdir -p "$1" && echo '{"private": true}' > "$1/package.json"
  (cd "$1" && shift && npm install --silent --no-audit --no-fund "$@")
}
install dart sass@1.109.0 sass-embedded@1.109.0
install dart2 sass@2.3.0
# The build tools with what a small project needs, for `tools` and `engine`.
install vite vite@8.4.6 vue@3 @vitejs/plugin-vue bootstrap@5.3.9 &
install webpack webpack@5.114.4 webpack-cli@8 webpack-dev-server@6.4.1 sass-loader@17.2.0 css-loader@7 style-loader@4 \
  mini-css-extract-plugin@2 bootstrap@5.3.9 &
wait
[ -d sass-spec/node_modules ] || (cd sass-spec && npm install --silent --no-audit --no-fund)
echo "$work"

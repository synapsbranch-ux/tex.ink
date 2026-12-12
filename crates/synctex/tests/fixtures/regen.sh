#!/bin/sh
# Rebuilds the SyncTeX fixtures with the local TeX Live:
#   crates/synctex/tests/fixtures/regen.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
for dir in "$here"/*/; do
  work=$(mktemp -d)
  cp -r "$dir"/. "$work"
  (cd "$work" && latexmk -norc -pdf -synctex=1 -interaction=nonstopmode -f main.tex >/dev/null 2>&1 || true)
  cp "$work/main.synctex.gz" "$dir/main.synctex.gz"
  rm -rf "$work"
done

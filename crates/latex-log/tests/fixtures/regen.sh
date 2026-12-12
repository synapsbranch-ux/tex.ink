#!/bin/sh
# Rebuilds the logs from the sources. Needs TeX Live with latexmk and biber.
set -u
cd "$(dirname "$0")"
for dir in errors missing_package warnings nested bibtex biber long_paths; do
  (cd "$dir" && latexmk -pdf -interaction=nonstopmode -f main.tex >/dev/null 2>&1)
done
(cd file_line_error && latexmk -pdf -interaction=nonstopmode -file-line-error -f main.tex >/dev/null 2>&1)
# Keep only sources and logs.
find . -type f ! -name '*.tex' ! -name '*.bib' ! -name '*.log' ! -name '*.blg' ! -name 'regen.sh' ! -name '*.json' -delete

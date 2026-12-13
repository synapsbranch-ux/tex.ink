#!/usr/bin/env bash
# Builds each template's preview.pdf, thumbnail.png and preview.json
# (page count) with the local TeX Live. Run after changing a template and
# commit the results: the server and the landing site use them as they are.
set -euo pipefail
cd "$(dirname "$0")/../templates"
only="${1:-}"
for dir in */; do
  slug="${dir%/}"
  [[ -n "$only" && "$slug" != "$only" ]] && continue
  [[ -f "$slug/template.toml" ]] || continue
  main=$(sed -n 's/^main *= *"\(.*\)"/\1/p' "$slug/template.toml")
  compiler=$(sed -n 's/^compiler *= *"\(.*\)"/\1/p' "$slug/template.toml")
  page=$(sed -n 's/^thumbnail_page *= *\([0-9]*\)/\1/p' "$slug/template.toml")
  out=$(mktemp -d)
  case "${compiler:-pdflatex}" in
    xelatex) engine=-xelatex ;;
    lualatex) engine=-lualatex ;;
    *) engine=-pdf ;;
  esac
  (cd "$slug/files" && latexmk "$engine" -interaction=nonstopmode -halt-on-error -outdir="$out" "${main:-main.tex}" >/dev/null) \
    || { echo "$slug: build failed, see $out" >&2; exit 1; }
  pdf="$out/${main%.tex}.pdf"
  cp "$pdf" "$slug/preview.pdf"
  pages=$(pdfinfo "$pdf" | sed -n 's/^Pages: *//p')
  pdftoppm -png -r 110 -f "${page:-1}" -l "${page:-1}" -singlefile "$pdf" "$out/thumb"
  # 480 px wide, enough for a sharp gallery card on high-density screens.
  ffmpeg -loglevel error -y -i "$out/thumb.png" -vf scale=480:-2 "$slug/thumbnail.png"
  printf '{ "pages": %s }\n' "$pages" > "$slug/preview.json"
  rm -rf "$out"
  echo "$slug: $pages pages"
done

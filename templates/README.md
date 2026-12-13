# Starter templates

Each folder is one template of the gallery: `template.toml` describes it,
`files/` holds the project it creates, and `thumbnail.png` and
`preview.pdf` are built from it by `scripts/build-templates.sh` (run it
after changing a template, and commit the results). The server embeds this
folder; the landing site reads it at build time.

# Image smoke tests

Documents that the TeX Live 2026 compiler image must build, run by
`.github/workflows/images.yml` with `latexmk` inside the image as the
unprivileged worker user. They use packages that only a full scheme has, so a
smaller install fails here rather than in a user's project.

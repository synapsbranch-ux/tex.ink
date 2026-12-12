# TeX Live 2026, the full scheme, as the base of the compiler image.
#
# Built rarely (it is large and slow): the compiler image is built FROM it.
#   docker build -f images/texlive.Dockerfile -t texink/texlive:2026 images/texlive
#
# Hardening (see images/texlive/texmf-hardening.cnf): no shell escape, TeX
# writes only below the project directory, and the whole tree is read-only
# and owned by root. Reads of host files are stopped by the compile sandbox.

FROM debian:trixie-slim AS install

ARG TL_YEAR=2026
# CTAN mirrors' tlnet for the release year, tried in order (a single mirror
# can be slow or down; mirror.ctan.org redirects to a random one). While
# TL_YEAR is the current release this is tlnet; after the next release use
# the historic archive, e.g.
# https://ftp.math.utah.edu/pub/tex/historic/systems/texlive/2026/tlnet-final
ARG TL_REPOSITORIES="https://mirrors.mit.edu/CTAN/systems/texlive/tlnet https://mirror.math.princeton.edu/pub/CTAN/systems/texlive/tlnet https://ctan.math.illinois.edu/systems/texlive/tlnet https://mirror.ctan.org/systems/texlive/tlnet"
# full for production; tests may build a smaller scheme (e.g. basic).
ARG TL_SCHEME=full

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl libfontconfig1 perl xz-utils \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /tmp/install-tl
RUN printf '%s\n' \
      "selected_scheme scheme-$TL_SCHEME" \
      "TEXDIR /opt/texlive/$TL_YEAR" \
      "TEXMFLOCAL /opt/texlive/texmf-local" \
      "TEXMFSYSVAR /opt/texlive/$TL_YEAR/texmf-var" \
      "TEXMFSYSCONFIG /opt/texlive/$TL_YEAR/texmf-config" \
      "TEXMFHOME /nonexistent" \
      "TEXMFVAR /tmp/texmf-var" \
      "TEXMFCONFIG /tmp/texmf-config" \
      "instopt_adjustpath 0" \
      "instopt_letter 0" \
      "tlpdbopt_autobackup 0" \
      "tlpdbopt_install_docfiles 0" \
      "tlpdbopt_install_srcfiles 0" \
      > texlive.profile \
 && for repo in $TL_REPOSITORIES; do \
      echo "trying $repo"; \
      rm -rf /opt/texlive bin tlpkg; \
      curl -fsSL --retry 3 --max-time 300 "$repo/install-tl-unx.tar.gz" \
        | tar -xz --strip-components=1 \
      && head -1 release-texlive.txt | grep -q "version $TL_YEAR\$" \
      && TEXLIVE_INSTALL_ENV_NOCHECK=1 ./install-tl --no-interaction \
           --profile=texlive.profile --repository="$repo" \
      && touch /tmp/installed && break; \
    done \
 && test -f /tmp/installed \
 && rm -rf /tmp/install-tl /tmp/installed

COPY texmf-hardening.cnf /tmp/texmf-hardening.cnf
# LuaLaTeX's font database is built into TEXMFSYSVAR (read by every build;
# TEXMFCACHE lists it before the per-build TEXMFVAR).
RUN cat /tmp/texmf-hardening.cnf >> "/opt/texlive/$TL_YEAR/texmf.cnf" \
 && rm /tmp/texmf-hardening.cnf \
 && arch="$(ls /opt/texlive/$TL_YEAR/bin)" \
 && ln -s "/opt/texlive/$TL_YEAR/bin/$arch" /opt/texlive/bin \
 && PATH="/opt/texlive/bin:$PATH" mktexlsr \
 && PATH="/opt/texlive/bin:$PATH" fmtutil-sys --all > /dev/null \
 && PATH="/opt/texlive/bin:$PATH" TEXMFVAR="/opt/texlive/$TL_YEAR/texmf-var" \
      luaotfload-tool --update --force > /dev/null

FROM debian:trixie-slim

ARG TL_YEAR=2026
# perl runs latexmk; fontconfig lets XeLaTeX and LuaLaTeX find system fonts.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates fontconfig ghostscript perl \
 && rm -rf /var/lib/apt/lists/*

COPY --from=install /opt/texlive /opt/texlive

# Read-only for everyone but root, and nothing setuid.
RUN chown -R root:root /opt/texlive \
 && chmod -R a-w,u+w /opt/texlive \
 && find /opt/texlive -perm /6000 -type f -exec chmod ug-s {} + \
 && mkdir -p /usr/share/fonts \
 && ln -s "/opt/texlive/$TL_YEAR/texmf-dist/fonts/opentype" /usr/share/fonts/texlive-opentype \
 && ln -s "/opt/texlive/$TL_YEAR/texmf-dist/fonts/truetype" /usr/share/fonts/texlive-truetype \
 && fc-cache -f > /dev/null

ENV PATH=/opt/texlive/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    TEXLIVE_YEAR=$TL_YEAR \
    TEXMFVAR=/tmp/texmf-var \
    TEXMFCONFIG=/tmp/texmf-config

# The package catalog for `texink-cli packages import`:
#   docker run --rm texink/texlive:2026 cat /opt/texlive/2026/tlpkg/texlive.tlpdb > texlive.tlpdb
RUN test -s "/opt/texlive/$TL_YEAR/tlpkg/texlive.tlpdb" \
 && tex --version | grep -q "TeX Live $TL_YEAR" \
 && kpsewhich -var-value shell_escape | grep -qx f \
 && kpsewhich -var-value openout_any | grep -qx p \
 && kpsewhich -var-value openin_any | grep -qx p

# The compile worker: texink-compiler on top of the TeX Live 2026 image.
#
#   docker build -f images/compiler.Dockerfile -t texink/compiler .
#
# The worker holds no secrets besides its worker key, dials out to the server,
# and runs every build in a sandbox. Give the container what the sandbox
# tiers need (see docs/deploy.md): gVisor's runsc, or user namespaces for
# bubblewrap. It runs as an unprivileged user.

ARG TEXLIVE_IMAGE=ghcr.io/synapsbranch-ux/tex.ink/texlive:2026

FROM rust:1.97-slim-trixie AS build
# aws-lc (rustls) builds C code.
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p texink-compiler \
 && cp target/release/texink-compiler /usr/local/bin/texink-compiler

FROM ${TEXLIVE_IMAGE}

RUN apt-get update \
 && apt-get install -y --no-install-recommends bubblewrap tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /var/cache/texink --create-home texink

COPY --from=build /usr/local/bin/texink-compiler /usr/local/bin/texink-compiler

USER texink
ENV TEXINK_COMPILER_CACHE_DIR=/var/cache/texink
VOLUME /var/cache/texink
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/texink-compiler"]

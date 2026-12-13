# The TexInk server: API, collaboration, compile scheduler, jobs, the web app
# at / and the admin console at /admin, plus texink-cli for operators.
#
#   docker build -f images/server.Dockerfile -t texink/server .
#
# Configure it with TEXINK_* environment variables (see docs/config.md) or a
# texink.toml mounted at /etc/texink/texink.toml. Builds for amd64 and arm64.

FROM rust:1.97-slim-trixie AS rust
# aws-lc (rustls) builds C code.
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
ENV SQLX_OFFLINE=true
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p texink-server -p texink-cli \
 && cp target/release/texink-server target/release/texink-cli /usr/local/bin/

FROM node:22-trixie-slim AS web
RUN corepack enable
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile \
 && pnpm --filter @texink/web build \
 && pnpm --filter @texink/admin build

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tini curl postgresql-client \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /var/lib/texink --create-home texink
COPY --from=rust /usr/local/bin/texink-server /usr/local/bin/texink-cli /usr/local/bin/
COPY --from=web /src/apps/web/build /usr/share/texink/web
COPY --from=web /src/apps/admin/build /usr/share/texink/admin

USER texink
WORKDIR /var/lib/texink
ENV TEXINK_CONFIG=/etc/texink/texink.toml \
    TEXINK_MODE=production \
    TEXINK_SERVER__BIND=0.0.0.0:8080 \
    TEXINK_SERVER__WEB_DIR=/usr/share/texink/web \
    TEXINK_SERVER__ADMIN_DIR=/usr/share/texink/admin \
    TEXINK_STORAGE__LOCAL_PATH=/var/lib/texink/blobs
EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=3s --start-period=20s \
  CMD curl -fsS http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/texink-server"]

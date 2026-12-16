# The public site (apps/landing), prerendered and served by Caddy.
#
#   docker build -f images/landing.Dockerfile -t texink/landing .
#
# Build arguments set the addresses baked into the pages (docs/deploy.md,
# "Landing site"). Listens on $PORT (default 80); TLS ends in front of it.

FROM node:22-trixie-slim AS build
ARG TEXINK_APP_URL=https://app.tex.ink
ARG TEXINK_SITE_URL=https://tex.ink
ARG TEXINK_CONTACT_EMAIL=hello@tex.ink
ENV TEXINK_APP_URL=$TEXINK_APP_URL \
    TEXINK_SITE_URL=$TEXINK_SITE_URL \
    TEXINK_CONTACT_EMAIL=$TEXINK_CONTACT_EMAIL
RUN corepack enable
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile \
 && pnpm --filter @texink/landing build

FROM caddy:2.10-alpine
COPY images/landing.Caddyfile /etc/caddy/Caddyfile
COPY --from=build /src/apps/landing/build /srv

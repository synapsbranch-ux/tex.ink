# TexInk on a container platform

The server image (`ghcr.io/<owner>/tex.ink/server`) runs on any platform
that runs a container with a public HTTPS port and long-lived connections
(Fly.io, Render, Railway, Google Cloud Run with session affinity, Azure
Container Apps):

- Port 8080, health check `GET /health`, readiness `GET /health/ready`.
- Settings as environment variables (`TEXINK_<SECTION>__<KEY>`, see
  `docs/config.md`); set `TEXINK_MIGRATE=true` on one service.
- A managed PostgreSQL 16 or later (`TEXINK_DATABASE__URL`), S3-compatible
  storage for files (`TEXINK_STORAGE__BACKEND=s3`), and Zitadel Cloud or a
  self-hosted Zitadel for sign-in.
- WebSockets and server-sent events must stay open for at least an hour
  (collaboration, compile progress, notifications).
- With several instances, set `TEXINK_SERVER__INTERNAL_URL` to an address
  the instances reach each other on.

Compile workers are the exception: their sandbox needs gVisor or user
namespaces, which most platforms do not offer. Run them on virtual machines
(`deploy/compose` with only the `compiler` service, or
`infra/hetzner`), pointing `TEXINK_COMPILER_SERVER_URL` at the server's
public URL and sharing `TEXINK_COMPILE__WORKER_KEY`. Workers dial out, so
they need no open port.

Backups: run `texink-cli backup create` daily with the platform's scheduler
(it is in the server image).

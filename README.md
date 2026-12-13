# TexInk

TexInk (tex.ink) is a collaborative LaTeX editor in the browser: write LaTeX next to a live PDF preview, with real-time co-editing, review tools, history, AI assistance and integrations.

This repository holds version 2: a Rust backend (`texink-server`, `texink-compiler`, `texink-cli`), three SvelteKit applications (web app, admin console, landing site) and the deployment files.

`docs/plan.md` lists every work item and its status. To run TexInk for real, start with `docs/deploy.md`.

## Run it

Requirements: Rust (version pinned in `rust-toolchain.toml`), Node 22 with pnpm 10, PostgreSQL 16, and [`just`](https://github.com/casey/just).

```sh
cp texink.example.toml texink.toml
cargo run -p texink-cli -- migrate   # needs PostgreSQL at database.url
cargo run -p texink-cli -- seed      # optional development accounts
just dev        # starts texink-server on http://localhost:8080
DATABASE_URL=postgres://texink:texink@localhost:5432/texink just test
just check      # format, lint and type checks
```

Build the frontends with `pnpm --filter @texink/web build` and `pnpm --filter @texink/admin build` and set `server.web_dir` and `server.admin_dir` to serve them. `curl localhost:8080/health` answers when the server is up. The API's OpenAPI document is at `/api/v1/openapi.json`.

## Layout

- `crates/`: Rust workspace (server, compile worker, CLI and their module crates)
- `apps/`: web app, admin console, landing site
- `packages/`: editor, collaboration client, generated API client, UI kit
- `deploy/`: Docker Compose, PaaS and Kubernetes (Helm) topologies
- `images/`: server, compile worker and TeX Live 2026 images
- `infra/`: Terraform for a one-machine install on Hetzner Cloud
- `templates/`: starter templates shown in the gallery
- `tests/`: browser tests (`tests/e2e`), sandbox and image checks
- `docs/`: plan, decisions, configuration, deployment, security and the collaboration socket protocol

## Operating it

- `docs/deploy.md`: topologies, Zitadel, workers, email, payments, integrations, upgrades, backups and the admin console.
- `docs/config.md`: every setting.
- `docs/security.md`: the security model.
- `texink-cli --help`: migrations, the package catalog, plans, banners and backups.

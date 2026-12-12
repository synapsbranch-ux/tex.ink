# TexInk

TexInk (tex.ink) is a collaborative LaTeX editor in the browser: write LaTeX next to a live PDF preview, with real-time co-editing, review tools, history, AI assistance and integrations.

This repository holds version 2: a Rust backend (`texink-server`, `texink-compiler`, `texink-cli`), three SvelteKit applications (web app, admin console, landing site) and the deployment files.

The build is in progress. `docs/plan.md` lists every work item and its status.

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

`curl localhost:8080/health` answers when the server is up. The API's OpenAPI document is at `/api/v1/openapi.json`.

## Layout

- `crates/`: Rust workspace (server, compile worker, CLI and their module crates)
- `apps/`: web app, admin console, landing site
- `packages/`: editor, collaboration client, generated API client, UI kit
- `deploy/`: Docker Compose, PaaS and Kubernetes topologies
- `docs/`: plan, decisions, configuration, deployment, security and the collaboration socket protocol

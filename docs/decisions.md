# Decisions

One line per decision not fixed by the build prompt, with its reason. Newest last.

- Configuration uses `figment` (TOML + `TEXINK_` env, `__` as nesting separator): layered typed config with clear error messages and no extra runtime cost.
- Errors are `thiserror` enums per crate, converted at the HTTP edge to `{ "error": { "code", "message" } }` with stable snake_case codes: one place maps errors to status codes.
- Time values use `time` (not `chrono`): it is what `sqlx` and `jsonwebtoken` integrate with most cleanly and avoids two date crates.
- Integration tests start a private PostgreSQL with `initdb` on a temporary directory when `TEXINK_TEST_DATABASE_URL` is not set, so `cargo test` works without Docker.
- `apps/` and `packages/` are created by their own work items (W1 onward) rather than as empty SvelteKit shells now, so nothing ships as a placeholder screen.
- The OpenAPI document is committed at `packages/api-client/openapi.json`; CI regenerates it with `texink-server --print-openapi` and fails on any diff.

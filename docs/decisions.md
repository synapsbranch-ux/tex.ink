# Decisions

One line per decision not fixed by the build prompt, with its reason. Newest last.

- Configuration uses `figment` (TOML + `TEXINK_` env, `__` as nesting separator): layered typed config with clear error messages and no extra runtime cost.
- Errors are `thiserror` enums per crate, converted at the HTTP edge to `{ "error": { "code", "message" } }` with stable snake_case codes: one place maps errors to status codes.
- Time values use `time` (not `chrono`): it is what `sqlx` and `jsonwebtoken` integrate with most cleanly and avoids two date crates.
- Integration tests use `#[sqlx::test]` against `DATABASE_URL`, which creates and drops one database per test: isolation without a custom harness. CI provides PostgreSQL as a service container.
- Query macros build from the committed `.sqlx` cache (`SQLX_OFFLINE=true`), so building never needs a database; `cargo sqlx prepare --workspace` refreshes it after a query changes.
- `plan_limits` stores money in cents and sizes in bytes, with NULL meaning unlimited, so no sentinel values leak into the API.
- `apps/` and `packages/` are created by their own work items (W1 onward) rather than as empty SvelteKit shells now, so nothing ships as a placeholder screen.
- The OpenAPI document is committed at `packages/api-client/openapi.json`; CI regenerates it with `texink-server --print-openapi` and fails on any diff.
- Personal access tokens are `tink_` + 32 random bytes (base64url) and stored as SHA-256: the token has full entropy, so a slow hash adds nothing, and the prefix tells the server which verifier to use.
- The admin check reads the `admin` project role and the `amr` claim (`mfa`, `otp`, `u2f`, `hwk`, `swk`) from the Zitadel access token, so no extra call to Zitadel is needed per request.
- Auth tests sign tokens with Ed25519 keys generated at test time instead of a committed private key, so secret scanning stays clean.
- Entitlements resolve per workspace (personal or team). Among active subscriptions and grants the highest monthly value wins (price x seats), with a subscription beating a grant on a tie, so a contract grant never silently lowers a paid plan.
- A past-due subscription keeps its rights until `grace_until` (set by the billing module); a cancelled one keeps them until `current_period_end`.
- Personal access tokens can be created only from a browser session, never by another token, so a leaked token cannot spawn more.
- Burst limits are per-replica token buckets keyed by (bucket, account/token/IP), bounded to 100k keys with full buckets dropped first; with N replicas the effective burst is at most N times the limit, which is acceptable for abuse protection.
- Archive and trash are per member (each collaborator tidies their own dashboard). Permanent deletion is the owner's, only from their trash; other members leave instead.
- Project settings (name, compiler, spellcheck language) are owner-only, following the role matrix in the build prompt.
- Project lists are filtered and sorted in the server after one indexed query per user: lists are per-member and small, and this keeps the SQL static and checked at build time.
- Strangers get `not_found` (not `forbidden`) for projects they are not members of, so ids do not reveal that a project exists.
- S3 presigned uploads bind `x-amz-checksum-sha256` into the signature: the storage service then accepts only the exact declared bytes, which also fixes their size. `content-length` cannot be bound through `object_store`'s signer, so the checksum carries that guarantee.
- The local-disk backend presigns URLs to the server's own `/api/v1/blobs/{hash}` endpoint with an HMAC over method, hash, size and expiry, so development and single-host installs follow the same upload flow as S3.
- CI and local tests use SeaweedFS as the S3-compatible service: MinIO no longer publishes server binaries, and SeaweedFS is one static binary pinned by SHA-256.
- Uploaded files with a known text extension, valid UTF-8, no NUL byte and at most 4 MiB become editable documents; everything else stays binary. Single uploads are capped at 100 MiB.
- Storage use is the sum of entry sizes across a workspace's projects (documents count their UTF-8 size), so a file copied into two projects counts twice for the quota even though the blob is stored once.
- The first `.tex` document containing `\documentclass` becomes the main document when the project has none.
- Orphaned blobs are deleted after a one-hour grace period by a maintenance pass on the `jobs` role, serialised across replicas with a PostgreSQL advisory lock.
- In development an empty `security.encryption_key` is replaced by a random per-process key; production refuses to start without one.
- Zip import limits: 500 MiB archive, 10,000 entries, 100 MiB per file, 1 GiB expanded, 100:1 ratio for entries over 1 MiB, depth 20. Symlinks and archiver junk (`__MACOSX`, `.DS_Store`, `._*`, `.git`) are skipped; traversal, encrypted entries and case-insensitive duplicates fail the import.
- An archive is spooled to a temporary file and unpacked one entry at a time on a blocking thread, each read capped at its declared size, so lying headers cannot exhaust memory.
- A zip whose files all sit in one folder is imported without that folder.
- A copy goes to the caller's personal workspace and shares blobs with the source (reference counts), so copying costs no object storage.
- Each project has one `yrs` document. A text file is the shared text `doc:<entry id>` inside it, so one socket and one sync cover a whole project and a copy is a single update.
- Collab state is a snapshot row (`collab_snapshots`) plus an append-only update log (`collab_updates`). Every append sends `pg_notify('texink_collab_updates', project_id)`; replicas apply each other's updates from the log, and the lease owner compacts the log into the snapshot. No extra broker is needed.

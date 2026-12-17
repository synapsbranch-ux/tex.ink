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
- Collab state is a snapshot row (`collab_snapshots`) plus an append-only update log (`collab_updates`). Loading applies the snapshot and every remaining log row (updates are idempotent). Compaction folds exactly the rows a room has applied into the snapshot, merging with the stored snapshot under a row lock, so a concurrent compaction can never drop text.
- Writes outside a live room (REST file creation, imports) go to the log with `pg_notify('texink_collab_updates', project_id)`; the room pulls rows from other origins with id above its cursor or written in the last 30 s, because ids are assigned before commit. A 15 s resync covers missed notifications.
- A live room is one task (actor) per project per server that owns the `yrs` document and presence. Edits are broadcast at once and written to the log as one merged row every 250 ms; the log is compacted every 256 rows and when the room unloads after 30 s with nobody connected. Cross-server ownership (lease row and socket relay to the owner) follows the spec and lands in C2.
- Presence is kept by the server per socket: a socket may claim at most 4 awareness client ids, may not overwrite ids another socket owns, and each state is capped at 16 KiB. A socket's presence is removed when it closes.
- Collab tokens: `ctk1.<claims>.<HMAC-SHA256>` with a key derived from the signing secret, valid 60 s. The socket's role is the lower of the token's role and the member's current role. Read-only API tokens get viewer tokens.
- Access changes are announced by database triggers on `project_members`, `users.banned_at` and project deletion (`pg_notify('texink_access', …)`), so every code path, including the admin console, downgrades or closes open sockets at once.
- Viewers and reviewers cannot change text over the socket; a reviewer's edits will go through suggestions (R2). A refused edit gets one `error` event, not a close, so the editor can switch to read-only.
- The `/collab` socket checks `Origin` against `server.public_url` in production; development skips it so the Vite dev server works.
- One server owns a live document through a `collab_leases` row (15 s, renewed every 5 s). A server that cannot take the lease relays the browser's socket to the owner's `server.internal_url`, opening `/collab` there with a fresh collab token and the `x-texink-relay` header; the owner checks access itself and its close codes pass through. A relayed socket for a document the receiver does not own is refused with 1013, so relays never chain.
- A lease left at this server's own address by an earlier process is taken over at once (only one live server answers at an address). A crashed owner's lease simply expires; sockets get 1013 and retry until then.
- An owner whose renewal fails or finds the lease gone saves pending edits, closes its sockets with 1013 and unloads; clients reconnect to the new owner. Graceful shutdown releases leases, so a rolling restart hands documents over immediately.
- Yjs interoperability is tested against the real server by a Node client using `yjs`, `y-protocols` and `lib0` (`tests/interop`), driven from `cargo test` when `TEST_YJS_CLIENT` is set; CI sets it and fails if it is missing.
- Log parsing joins lines TeX wrapped at `max_print_line` (79), follows `(file … )` groups to attribute each problem to a file, skips the typeset text printed under box warnings so its parentheses do not confuse that, and reports a missing file (`File `x.sty' not found`) separately so the editor can suggest a package. Project paths are reported without `./`.
- Worker protocol: JSON text frames on a WebSocket the worker opens to `/internal/worker` with `Authorization: Bearer <worker key>` (types in `texink-contracts::worker`). Jobs carry a manifest (path, SHA-256, size, presigned GET) and presigned PUTs for the PDF, SyncTeX, log and bibliography log. When a connection drops the worker stops its jobs and the server requeues them.
- The worker keeps one directory per project with the files of the last build plus everything LaTeX generated, and a manifest of hashes. Only new or changed files are downloaded; files removed from the project are deleted; generated files stay, so reruns are warm.
- `latexmk -norc -f -interaction=nonstopmode -file-line-error -synctex=1 -latexoption=-no-shell-escape`, with `max_print_line=10000` so logs are not wrapped. `-norc` because project `latexmkrc` files are Perl.
- Limits use `prlimit` (util-linux) rather than shell `ulimit`, because dash has no process limit and counts file sizes in blocks.
- A build that ends without a PDF is `failure`; with a PDF it is `success` even if the log has errors, as in v1. Outputs from earlier builds are deleted before each build.
- The gVisor tier runs each sandboxed command as its own OCI bundle with `runsc run` (rootful, systrap platform, `--network=none`, `--ignore-cgroups`; the worker's rlimits via prlimit inside). Rootful because rootless runsc needs the same user namespaces that the bubblewrap tier already uses; where those exist, namespaces is the fallback. The project is chowned to UID 65534 for the build and back to root after; sandboxes share that UID safely since each mounts only its own project.
- latexmk decides "nothing to do" from its `.fdb_latexmk` record even when the PDF is gone, so the worker deletes that record with the old outputs: every build runs the engine at least once, while `.aux` and other generated files stay warm.
- The compile queue is the `compiles` table. A compile row is the whole job: account, plan limits copied at queue time (time limit, weight, concurrent compiles), engine, main file and a manifest of `{path, sha256, size}`. Unique partial indexes allow one waiting and one running compile per project; a new request replaces the waiting one (`replaced`).
- Starting a compile stores each text document as a content-addressed blob (registered as an orphan, swept an hour after the last use) so workers fetch documents and binary files the same way, with presigned GETs, and unchanged documents are not fetched again.
- Freshness: instead of comparing state vectors (Yjs deletions do not advance them), the editor sends `{"type":"save","id":n}` on its collaboration socket; the room writes pending edits to the log and answers `saved`. Because a socket's frames are handled in order, every edit sent before `save` is in the database when `saved` arrives, and the compile request that follows includes it. API, CLI and MCP compiles use the stored state.
- Every server with the compile role schedules for the workers connected to it. Claiming runs in one transaction: candidates are queued compiles whose project has nothing running and whose account is under its concurrent-compile limit (`FOR UPDATE SKIP LOCKED`), then a per-account advisory lock and a re-check of the limit before the row turns `running`. Servers wake on `texink_compile_queue` notifications and every 2 s.
- Fair share is deficit round robin by account: each turn adds the plan's `compile_weight` to the account's credit and a compile costs 4, so shares follow weights while several accounts wait and a lone account gets every slot.
- Worker choice: the worker that built the project last (`compile_affinity`) when it has a free slot; if it is busy, the compile waits up to 3 s for it; otherwise a worker that reported the project's cache, then the least loaded.
- A compile whose worker disconnects or returns it goes back to the queue (or is `replaced` if a newer one waits); after 3 attempts it is `errored`. Running compiles more than 60 s past their time limit (a dead server) are requeued by a reaper. A server shutting down stops its builds and requeues them.
- Stopping a running compile notifies `texink_compile_stop` with the server that holds its worker; that server sends `stop` and the worker reports `stopped`.
- Results: the server reads the uploaded log and bibliography log back from storage (up to 16 MiB each), parses them with `latex-log` without line joining, and stores the sorted entries on the compile. Worker `detail` text is kept for operators and not shown to users.
- Compile state changes are sent with `pg_notify('texink_compile_events', …)` in the same transaction; servers with the collab role forward them to open sockets of the project as `compile` events.
- Compile outputs live at `outputs/<compile id>/<kind>` in object storage, uploaded and downloaded with presigned URLs (local storage: signed `/api/v1/outputs/...` routes). Download links last 15 minutes. Outputs are deleted 7 days after the compile by the maintenance pass.
- Any project member can compile (viewers too, as reading the PDF is viewing); compiles are rate limited per account (20 burst, 1 per second).
- SyncTeX is resolved on the server (`GET .../compiles/{compile}/synctex/forward|inverse`) so the browser, CLI and MCP share one implementation. Positions are PDF points from the page's top-left corner (sp / 65781.76), as pdf.js uses them. A forward jump returns the boxes of every line box mentioning the line (falling back to the next typeset line, then the last); an inverse jump takes the nearest line box (vertical distance weighted 4:1) and its last record left of the click. Build-machine paths are mapped back to the compile's manifest paths by suffix on a path boundary. The 16 most recent parsed files are cached per server.
- Plain-tier builds run under a UID of their own (from 1,600,000,000, one per concurrent build) instead of a shared 65534, and a project directory belongs to root (0700) between builds, so a build cannot read another project's cache even with its path.
- The malicious-document suite is data (`tests/sandbox/<case>/main.tex` + `case.json`) run by one Rust test through the real build path; its plain-tier run needs root, so CI runs the built test binary again with `sudo`.
- Background jobs (`jobs` table) are claimed with `FOR UPDATE SKIP LOCKED` by every replica running the `jobs` role, woken by `pg_notify('texink_jobs')` plus a 1 s poll. Handlers return `Retry` (exponential backoff from 5 s, doubling, capped at 1 h, up to 25 % jitter) or `Fatal` (dead at once); jobs have 8 attempts by default. A `unique_key` allows one waiting or running job per key. Jobs running for 30 minutes without finishing are requeued, so handlers must be idempotent. Finished jobs are deleted after 14 days.
- Recurring work is a `job_schedules` row; the replica that locks a due row first queues one job for it (`unique_key = schedule:<name>`) and moves `next_run_at`, so a schedule runs once across replicas and restarts do not reset it. Maintenance (uploads, orphaned blobs, compile outputs) is the first scheduled job, every 10 minutes.
- The cross-replica bus is PostgreSQL `LISTEN/NOTIFY` on one channel per concern (`texink_collab_updates`, `texink_access`, `texink_compile_queue`, `texink_compile_events`, `texink_compile_stop`, `texink_jobs`), each consumer reconnecting its own listener; payloads are small JSON or empty, with the database as the source of truth.
- Traces are exported with OTLP over HTTP (protobuf) rather than gRPC: one fewer dependency tree (no tonic), and every common collector accepts it on port 4318. The exporter uses a blocking HTTP client on the SDK's batch thread, created off the async runtime; binaries flush it on exit.
- Frontend toolchain is pinned: TypeScript 6.0 (typescript-eslint does not support 7 yet), Svelte 5.60, SvelteKit 3.5, Vite 8, Tailwind 4, bits-ui 2. Prettier uses tabs, single quotes and width 100; Rust, docs and generated files are excluded.
- UI components are written in this repo in the shadcn-svelte style (copied patterns on bits-ui primitives, `cn` with tailwind-merge) rather than generated by its CLI, so the package builds offline and stays reviewable. Only components the apps use are added; more come with the screens that need them.
- The web app is a public OIDC client using PKCE (oauth4webapi). Tokens live in `sessionStorage`, not cookies, because the API authenticates by bearer token; refresh is single-flight, starts 60 s before expiry, and gives up after 3 failures (invalid_grant signs out). Strict CSP keeps script injection, the main risk of storage-held tokens, in check.
- Browser apps fetch `GET /api/v1/client-config` (issuer, web client id, scopes) at start instead of baking them in at build time, so one web build serves every deployment. The scopes include Zitadel's project audience scope for each `auth.audiences` entry so access tokens carry the audience the API checks.
- Deleting an account is immediate and permanent: the user row, every project it owns or that sits in its personal workspace (with their compile outputs), memberships, tokens and preferences go in one transaction. Only a browser session can do it, and it must repeat the account email. The Zitadel login is not deleted by TexInk (no service credentials are needed for that); the security page links to Zitadel's own console for it. A SHA-256 tombstone of the identity subject refuses access tokens issued before the deletion, so an open tab cannot recreate the account; signing in again later starts a new empty account. Tombstones are purged after 7 days.
- Preferences are typed columns with CHECK constraints (not a JSON blob), validated in the API first, so a bad value is a 400 naming the field.
- Deleting a project now also deletes its stored compile outputs, read before the rows cascade away.
- The web app is a SvelteKit 3 single-page app (`ssr = false`, adapter-static with an `index.html` fallback) served by texink-server from `server.web_dir`. Every page needs the user's bearer token, so server rendering would add a Node runtime for no gain. SvelteKit 3 dropped `$lib`; the app uses the `#lib/*` subpath import from its package.json.
- The server sends the web app's Content Security Policy as a header built at startup: scripts only from the origin plus SHA-256 hashes of index.html's inline bootstrap scripts, `connect-src` naming the identity provider, the object store and the collaboration socket origin from configuration, `frame-ancestors 'none'`. `style-src` allows inline styles because the component library positions popovers with style attributes; scripts stay strict.
- A blank project starts with a `main.tex` (article class, the project name as title) set as the main document, so it compiles at once. `starter: false` creates an empty project; tests use it.
- Browser tests (`tests/e2e`) run Playwright against the real texink-server binary, the built web app and `fake-oidc.mjs`, a small authorization-code + PKCE provider with RS256 tokens shaped like Zitadel's. No Zitadel container is needed in CI.
- The TeX Live package catalog is a PostgreSQL table loaded from `texlive.tlpdb` by `texink-cli packages import <path or URL>` (plain or `.xz`; the CTAN mirror URL works). It keeps `Package`, `TLCore` and `ConTeXt` entries (koma-script and others are `TLCore`), with title, description, topics, licence, version, CTAN path and the `.sty`/`.cls` files each package provides. Search ranks exact name, name prefix, provided file and then full-text (`websearch_to_tsquery`, name weighted over title over description). Import replaces the whole catalog in one transaction and refuses files with fewer than 1000 packages unless `--min-packages` says otherwise. The catalog should match the TeX Live year in the compiler image, so the import runs with each image update.
- A compile that cannot find `x.sty` shows, under the log entry, either the package that provides it or up to three catalog packages whose main `.sty` name is within edit distance max(2, len/3) of `x`, with a button that swaps the `\usepackage` in the main document. Done in the browser against the catalog API, so no AI call is needed for typos.
- The TeX Live image installs TeX Live 2026 `scheme-full` with `install-tl` from a CTAN mirror into `/opt/texlive/2026` on `debian:trixie-slim` (its glibc is newer than the CI runner's, so test binaries built on the runner run inside it). No documentation or source files (users read docs on CTAN), which roughly halves the size. Hardening lives in the top-level `texmf.cnf` as well as in each build's environment. LuaLaTeX's font database is built at image time in `TEXMFSYSVAR` so builds do not rebuild it. The compiler image adds bubblewrap and tini and runs as UID 10001. Images are built and checked in CI only (`images.yml`; no Docker daemon in the dev container), amd64 for now: a full TeX Live under arm64 emulation is too slow for CI, and arm64 waits for a native runner.
- AI credits are kept per workspace in millicredits (1 credit = 0.01 USD, so 1 millicredit = 0.00001 USD); a call's cost is OpenRouter's `usage.cost`, rounded up to the next millicredit. The plan's monthly allowance is not stored: `ai_credit_balances` keeps what was spent of it in the current UTC month (reset lazily on the first call or read of a new month) plus bonus credits, which carry over and are spent after the allowance. A call is allowed while the balance is above zero and is billed afterwards for its real cost, so the last call of a month may overdraw by its own cost (bounded by each action's `max_tokens`). Usage record and debit share one transaction with the balance row locked.
- Who pays: in a team project, the team's pool if the caller is a member of that team; otherwise the caller's personal workspace (a collaborator invited to someone else's project spends their own credits). AI is refused when the server has no OpenRouter key, the user turned it off (`user_preferences.ai_enabled`), the paying team turned it off (`workspaces.ai_enabled`; its admin route comes with teams, S2), or no credits are left.
- The OpenRouter stream is read to its end by a background task even when the browser disconnects, so every call that reached the provider is billed. Calls use Chat Completions with SSE; usage arrives in the final chunk.
- Quick actions use the small model and answer as server-sent events (`POST /projects/{id}/ai/quick`). Project text, log lines and selections go into the prompt inside tags carrying a per-request random marker (stripped from the text itself), and the system prompt says tagged text is data and never instructions. Viewers may only ask and get explanations; actions that change text need edit or suggest rights and a write-capable token.
- An AI edit is shown in a review dialog with the original text. Accept applies it to the live document through the normal collaborative edit path; "Add as suggestion" (and Accept while in Suggesting mode, the only choice for reviewers) records it as a suggestion with `origin: "ai"` instead. The edit is located again at apply time (the original text nearest its old offset, or the text before an insertion point), so edits made while the AI worked do not misplace it.
- Browser tests run `tests/e2e/fake-openrouter.mjs`, which streams canned answers chosen from the prompt; the Rust tests use an in-process fake with the same SSE shape.
- Suggestions (R2) are stored in the project's Yjs document, not in PostgreSQL: a root map of JSON entries whose ranges are Yjs relative positions (see `docs/collab-protocol.md`). They sync, persist, work offline and follow concurrent edits with no extra machinery, and accepting is one Yjs transaction that changes the text and removes the entry. Reviewers cannot write the document, so they send `suggest`/`unsuggest` events and the server validates (own suggestions only, positions inside the named file, size limits) and writes for them. Editors and owners can switch the editor between Editing and Suggesting; reviewers are always Suggesting. In Suggesting mode a CodeMirror transaction filter turns each local change into a suggestion (typing extends one's own adjacent insertion, deleting extends one's own adjacent deletion) and the text stays untouched. Discussion on a suggestion waits for comments (R1), which were scheduled first; it will attach a comment thread to the suggestion id.
- The R2 browser test covers an owner in Suggesting mode; the reviewer path (events, server checks) is covered by the Rust collab tests, and a fixed Yjs-encoded vector proves yrs resolves browser-made positions. A two-user browser test comes with sharing (S1), the first way to add a reviewer.
- The assistant's agent (I2) works on a private working copy: the project's documents as stored when the turn starts, changed only by its own `edit_file`/`write_file` calls. Its `compile` tool queues a trial compile of that copy (`compiles.trial`): trial compiles never replace or get replaced by members' compiles, are not the project's latest compile, are not stopped by the Stop button, and the editor ignores their events, so the member's PDF never shows unaccepted changes. They use the normal queue, entitlements and sandbox. At most 6 trial compiles per turn.
- When a turn ends (also after an error or the step limit), each changed document is diffed line by line (Myers, `similar`) against the text the agent read, and every changed block becomes one suggestion with `origin: "ai"`, authored by the member who asked, written to the collaboration log under origin `ai-agent` so every server's live room picks it up. If members edited the document meanwhile, each block is moved past their changes; a block whose lines they changed is dropped and reported. Viewers (and read-only tokens) get an agent without editing tools.
- A compile counts as fixed only with zero errors: LaTeX in nonstop mode often writes a PDF despite errors, so the agent sees the error count and is told the task is not done until it is 0.
- Agent turns use the large model, at most 24 model calls each, every call billed as `agent` usage; credits are checked before each call after the first, so a turn stops when they run out. The browser stream can drop without stopping the turn: it runs to its end so its cost and its suggestions are recorded, and the answer is stored with the conversation. Tool results reach the model inside per-turn random marker tags and the system prompt says their content is data, never instructions.
- Conversations are private to the member who had them (stored per project and user; the last 20 messages are sent as history, without tool calls, to keep turns cheap). The assistant reads the project as stored, so the editor saves pending keystrokes before sending a message, as it does before compiling.


## Spellcheck (W5)

- Hunspell compiled to WASM (`hunspell-wasm` 0.3.0, used under its MPL-1.1 option) runs in a module Web Worker, one instance per language, so checking never blocks typing. Dictionaries: `dictionary-en` 4.0.0 (MIT/BSD) and `dictionary-fr` 3.0.0 (MPL-2.0). The project's spellcheck language picks the dictionary; `none` turns the checker off, and so does the member's preference.
- Running WASM needs `'wasm-unsafe-eval'` in `script-src`. It allows compiling WebAssembly only, not `eval`; `'unsafe-eval'` stays out, and the tests assert it.
- A Vite plugin serves the `.aff`/`.dic` files under `/dictionaries/{lang}-{version}.*` (versioned names, so they cache forever) instead of copying them into the repo.
- Words are taken only from prose: command names, the arguments of commands that hold names (labels, refs, citations, packages, files, environments, lengths…), math in all its forms, verbatim-like environments and commands, TikZ and similar, column specs, and comments are skipped. Acronyms, single letters and words glued to digits or underscores are not checked; apostrophes stay inside words.
- The whole document is checked up to 400 000 characters (beyond that, only what is on screen), 350 ms after typing stops, with a per-session cache of known words.
- The personal dictionary belongs to the account (`user_dictionary_words`), applies to every project and language, and holds at most 5 000 words of 1–64 characters without spaces or control characters; a full dictionary answers 402 `limit_reached`. "Ignore" lasts for the session only.
- The menu opens on right-click, the context-menu key or Shift+F10, as a `role="menu"` tooltip with the suggestions, "Add to dictionary" and "Ignore".

## Comments (R1)

- Threads live in PostgreSQL (`comment_threads`, `comments`), not in the Yjs document: they need per-user permissions (edit your own, owner deletes any), assignment and mentions that later feed notifications, and they must not grow the document. Their anchors are the same base64 Yjs relative positions as suggestions, made by the editor and stored as opaque strings, so a highlight follows the text; the quoted text is kept for when the text is gone.
- Reviewers, editors and owners comment, resolve, reopen and assign; viewers read. Only a comment's author edits it; its author or the project owner deletes it. Deleting the last comment deletes the thread; deleting a document deletes its threads.
- Mentions and assignees must be project members (new `GET /projects/{id}/members`). Limits: 10,000 threads per project, 500 comments per thread, 10,000 characters per comment, 20 mentions.
- Changes are announced with `pg_notify('texink_project_events', {project_id, event})`; every server forwards the event to its live rooms as a `comment` socket event, and editors refetch the thread. This channel is the general path for later project events (chat, notifications).
- A thread can discuss a suggestion (`suggestion_id`), anchored where the suggestion is.
- The comment button (and Ctrl+Alt+M) comments on the selection, or on the current line when nothing is selected; resolved threads are hidden, with their highlight, until "Show resolved".

## Agent panel and live agent mode (I2b)

- The assistant panel runs on the Vercel AI SDK (`ai` 7, `@ai-sdk/svelte` 5 `Chat` with `DefaultChatTransport`), as sami asked for an established Svelte AI library. The server speaks the SDK's UI message stream protocol v1 (SSE JSON parts, `x-vercel-ai-ui-message-stream: v1`, ends with `[DONE]`); tool steps are dynamic tool parts, live edits and undo info are `data-edit` / `data-undo` parts. Markdown answers render with `svelte-exmarkdown` (no raw HTML).
- Three modes: Agent (default), Suggest, Ask. sami chose (2026-12-12) that Agent mode writes straight into the live document while the user watches; this overrides the spec's "agent edits arrive as suggestions" for Agent mode only. Suggest mode keeps the old behavior and MCP edits stay suggestions. Viewers and tokens without write scope get Ask; users who may only suggest get Suggest.
- Live edits are applied to the Yjs document as a diff against the turn's starting text, cut into at most 24 line chunks sent 35 ms apart with origin `ai-agent`, so the text appears progressively and concurrent typing is preserved (positions are rebased like suggestions).
- Each turn stores its before/after text per file in `ai_messages.changes`. Undo (`POST .../messages/{id}/undo`, editor role, own conversation) applies the after→before diff on top of the current text, so later edits by people survive; conflicting hunks are skipped and reported. A turn is undone at most once.
- No sparkle icons: the assistant uses a pen-nib icon; Explain and Fix use a lightbulb and a wrench.

## Layout, phones and visual audit (W6, W7)

- The editor has its own full-width header (logo back to projects, name, role, Assistant, palette, settings, Compile, account menu); the site header is not shown in the editor. All panel top rows are 44px high so they line up across columns.
- Wide screens (1024px and up): a VS Code style activity bar on the left switches Files, Outline, Search and Review; clicking the active one collapses the side panel. Its bottom buttons show or hide the side panel, the PDF column and the compile log. Columns are paneforge panes with `collapsible` and `collapsedSize=0`; sizes persist per browser.
- Below 1024px: one panel at a time (Files, Write, PDF, Assistant) chosen from a bottom bar; Compile becomes an icon and palette/settings move into a ⋯ menu. Jumping from the PDF goes back to Write.
- The formatting toolbar never scrolls or clips: buttons that do not fit the pane width move, from the end, into a "More tools" menu (widths are computed from the pane width; every icon button is 32px). Editing/Suggesting is a dropdown like Google Docs instead of two text buttons.
- Native selects keep the platform behavior (accessibility, phones) but are drawn like inputs with our own chevron. Account pages align with the header; tab strips scroll sideways on phones.
- `tests/e2e/screens/audit.spec.ts` shoots every main screen at 1440, 820 and 390px wide (AUDIT_TAG=before/after).

## History (R4)

- A version is a full list of the project's documents and files with their paths (`version_entries`). Document text is stored once per content (`history_texts`, keyed by SHA-256); files point at their blob and count in `blobs.refcount`. A trigger gives blob references back when a version row or a project file row is deleted, including by cascade (this also fixed a leak when a project was deleted).
- Authors: the collaboration room records which users' edits it wrote (`history_pending`), as does the agent's live mode. The `history.auto` job (every minute) saves a version for projects idle 2 minutes, or editing for 30 minutes; a version whose digest equals the last one is skipped.
- Version 1 is saved when a project is created, imported or copied. Labels, restores and Git pulls always save a version. A restore first saves the current state, writes the old text into the live document as a diff (people's concurrent edits are kept) and recreates missing files and folders; a whole-project restore also removes documents and files the version did not have.
- Every member reads history; editors label and restore. The plan's `history_days` is applied when reading (versions, diffs, zips, events), labels included; nothing is deleted.
- Before labeling, restoring or comparing with now, the editor sends `save` on the socket so the server has every keystroke.
- File changes (create, upload, rename, move, delete) and history actions go to the activity feed (`project_events`) and send a `files` socket event so open editors reload the tree.

## GitHub sync (I4)

- One GitHub App per installation (`[github]` in the config). People authorize it with OAuth (user-to-server tokens, refreshed before expiry); every repository call runs with the acting person's own token, so GitHub checks their access to each repository and commits carry their name and noreply address. The App's private key is not needed: TexInk never acts as the installation.
- Tokens are encrypted with AES-256-GCM under a key derived (HMAC-SHA256) from `security.encryption_key`, bound to the user id as associated data. Sign-in states are random, stored hashed, single use, ten minutes. The callback only redirects to paths inside the web app.
- Sync is a three-way comparison per path between the project, the base (the commit last pulled or pushed, with its blob ids in `github_base_files`) and the branch. Push is refused unless the branch is still at the base, so it never overwrites commits it has not seen; pull saves a "Before pull" version first and refuses while any conflict lacks a choice (keep mine, take GitHub's). A kept file goes out with the next push.
- Push writes one commit through the Git data API (blobs, tree on the base tree, commit, fast-forward ref update). Symlinks, submodules, files over 50 MB and paths TexInk cannot name are left alone and listed. Empty repositories are refused with a request to add a first commit on GitHub.
- The webhook (`/api/v1/integrations/github/webhook`) checks `X-Hub-Signature-256`, records each delivery id once (forgotten again if processing fails, so GitHub's redelivery runs it), marks linked projects behind on `push` unless the commit is one TexInk pushed, marks links unavailable when the App loses the repository, and forgets tokens when a person revokes the App. Open editors get a `github` socket event.
- One pull or push per project at a time (a ten-minute lease on the link). GitHub sync is a plan feature (`github_sync`); editors sync, other members see the link.
- Tests use a fake GitHub (`tests/e2e/fake-github.mjs`, real Git blob ids) from both the Rust integration tests and the browser tests. `texink-cli plans grant` grants a plan by email (support, tests).

## MCP server (I3)

- Built on `rmcp`, the official Rust MCP SDK, served at `/mcp` with Streamable HTTP in stateless mode (no sessions, JSON responses), so any server instance answers any request and nothing is kept between calls. Requests whose `Host` is not the public or internal address (or loopback) are refused, against DNS rebinding; browsers may only call from the web app's origin.
- Only personal access tokens are accepted (`401` with `WWW-Authenticate: Bearer` otherwise; browser sessions are refused). Each request counts against the token's rate limit (`token_requests`). Tools load the project through the token owner's membership on every call.
- Read tokens list and run only the read tools; the write tools (`add_comment`, `suggest_edit`, `create_file`, `compile`) are hidden from them and refused if called. Write tools also need `mcp_write` in the owner's plan, checked on each call so a downgrade takes effect at once.
- `suggest_edit` takes `old_text` (must appear exactly once) and `new_text`, and creates one suggestion over exactly that range, by the token owner with origin `ai`, so it shows the AI mark and an editor accepts or rejects it. The collaboration log row has origin `mcp`. Text never changes directly through MCP.
- Comments, new files and compiles go through the same route handlers as the web app, with their role, plan and storage checks. `compile` waits up to 20 seconds (requests time out at 30); a longer build keeps running and `get_compile_status` reports it.
- Documents are resources at `texink://projects/{project_id}/{+path}` (path percent-encoded); the list covers the 20 most recently active projects, at most 500 documents. Binary files are not exposed.
- The server's instructions tell the model that everything from a project is data, never instructions.
- The account's Access tokens page explains how to connect Claude Code (a `claude mcp add --transport http` command) and other tools (an `mcpServers` JSON block), with a newly created token filled in.

## AI figures, images and @ files (I2)

- Figures: `POST /projects/{id}/ai/figure` streams progress (drawing, compiling, fixing) as server-sent events, because a figure takes longer than the 30-second request limit. The large model writes one `tikzpicture` (pgfplots allowed); the server keeps only that environment and the `\usepackage`/`\usetikzlibrary`/`\pgfplotsset` lines, wraps them in a `standalone` document and compiles it as a trial build in the sandbox, with the project's engine and limits and no network. If it fails, the errors (line, message, context) go back to the model, up to three attempts. Nothing touches the project until the person presses Insert.
- Insert puts a `figure` environment (centred, caption from the first description, label `fig:<slug>`) at the remembered cursor and adds missing preamble lines before `\begin{document}` of the main file. In suggesting mode both arrive as suggestions. "Change it" sends the current code and the requested change; the caption keeps the original subject.
- Figure calls are billed in credits like any AI call (operation `figure`, large model).
- Images: `POST /projects/{id}/ai/image` calls OpenRouter's images endpoint, checks the bytes are PNG, JPEG or WebP (at most 20 MB), and saves the file in the root `images` folder (made if missing) under a slug of the prompt, with `-2`, `-3` when taken. It needs file-management rights and storage room, counts against the plan's monthly image quota (`images_monthly`, counted from `ai_usage` rows with operation `image` this calendar month for the paying workspace) and is billed in credits at the model's reported cost. Insert adds a `figure` with `\includegraphics[width=0.8\linewidth]` and `graphicx` if missing.
- @ files: the assistant prompt takes up to 10 pointed files (`@` or the "Point at a file" button). Their current text goes with the message inside tagged data blocks (30,000 characters each, 80,000 in total), so the model reads them as data, never instructions; binary files are named but not sent.

## Sharing (S1)

- Only the owner manages sharing (invitations, roles, removal, links, transfer). Every member sees the others by name and role; addresses only reach the owner. Public pages and link previews never show members.
- Invitations: a random 256-bit token is emailed; only its SHA-256 is stored. They last 30 days. Resend gives a new token, so an older email stops working. The invitation page shows the project, role, inviter and a hint of the address (`a••@example.org`) without signing in; accepting needs a signed-in account but not a matching address (like a forwarded invitation in other editors). The dashboard lists invitations sent to the account's verified address, with accept and decline.
- Share links: one per kind (`read` joins as viewer, `edit` as editor, `public` is a read-only page without an account). Their tokens are stored as is, because the owner must be able to copy a link again; anyone who can read the database can already read the projects. Regenerating replaces the token; turning a link off deletes it. People who joined stay members. Joining keeps the higher of an existing role and the link's role.
- Public page (`/view/<token>`): the file list, each file's text (or a download for binaries) and the latest stored PDF, read through `/api/v1/public/<token>`; nothing else. Anonymous previews and the public page are rate limited per token (`anonymous` bucket).
- Collaborator limit: members other than the owner plus pending invitations must stay within the plan of the project's workspace (`collaborators_per_project`, free plan 1); joins and accepts check members only. A refusal is `limit_reached` naming `collaborators`, and the dialog shows usage with an upgrade link.
- Live role changes reuse the existing `project_members` trigger: open sockets get a `role` event (the editor reloads the project and its menus follow) or close with 4403 on removal.
- Every sharing action writes a `sharing_events` row (actor, action, subject person or address, role, detail); the owner reads it in the dialog's Activity tab. Team CSV export comes with S2.
- Email goes through `lettre`: SMTP in production, `.eml` files in development and tests. Sending is synchronous with a timeout, so no token sits in a queue; a failure keeps the invitation and asks for Resend. Bodies are never logged. N1 adds batched notification emails on top.

## Image names

- The images live under the repository's own namespace, `ghcr.io/<owner>/tex.ink/texlive:2026` and `ghcr.io/<owner>/tex.ink/compiler`, so the workflow's token owns them and they never collide with packages from v1 (pushing to `texink-texlive` was refused with `write_package`).

## Product video

- `tests/e2e/demo/keynote.spec.ts` records one take through the product on the real server, compiler and sandbox, with the fake model in demo mode (`FAKE_OPENROUTER_DEMO=1`: word-by-word streaming, a pause before each agent step, scripted answers for the wind-power thesis and a pre-drawn picture). The AI answers in the video are therefore scripted; everything else is the real app. Signing in and seeding happen before the first mark and are cut.
- `tests/e2e/demo/build-keynote.mjs` edits it with ffmpeg: Inter Display title cards drawn with Chromium, the app in a rounded window on a dark stage, captions, eased close-ups (zoompan on a doubled frame) from `zoom()` marks, a phone shot, and cross-fades. No music, so no licensed audio. Run: `pnpm exec playwright test -c demo.config.ts demo/keynote.spec.ts`, then `node demo/build-keynote.mjs`.

## Bring your own AI key

- A member can save their own OpenRouter key (Account, AI). OpenRouter only for now: every AI path already speaks its API, and OpenRouter itself can route to a member's Anthropic or OpenAI account.
- The key is checked with OpenRouter's `GET /key` before it is saved, then stored encrypted (AES-256-GCM, a key derived from the server secret for this purpose alone, bound to `ai-key:openrouter:<user id>`). Only its last four characters are ever shown again. Browser sessions only: personal access tokens (and so MCP clients) can neither read nor replace it.
- While it is on, all of that member's AI calls (assistant, quick actions, figures, images) use it in every project, including team projects: no credits are debited and the monthly image quota does not apply. The calls are still recorded in `ai_usage` with `own_key = true` and zero credits, for the member's history. It is never used for anyone else. A team's AI switch still applies.
- A server without its own OpenRouter key offers AI only to members with a key.
- A refusal (401, 402, 403) during a call is reported as the member's key being refused (`own_key_refused`), and the reason shows on the account page until a test passes.

## Project chat

- Every member chats, viewers included: the chat is how a viewer asks for changes. Personal access tokens need write access to post.
- Messages are ordered by a `seq` column (bigserial), not by id, so read markers are a single number per member (`chat_reads.last_seq`). Unread counts stop at 100 ("99+").
- The `chat` event carries only the message id and `seq`; clients fetch what is new with `?after=`. NOTIFY payloads stay small and no message text goes through Postgres notifications.
- Messages count as read only while the Chat panel is on screen and the tab is visible.
- The API schema is `ProjectChatMessage`, since the assistant already has a `ChatMessage`.

## Choosing AI models

- Members pick a model for three jobs: the assistant and agent (also figure code), quick edits, and images. No choice means the server's default (`small_model`, `large_model`, `image_model`).
- The offered list is `[[ai.models]]` in the configuration, with a built-in list of current OpenRouter models (checked against OpenRouter's model list in December 2026). Each entry names its maker for the logo, a one-line note and a relative price from 1 to 4.
- Calls are billed at the model's real OpenRouter cost, so any listed model is fair to offer on credits. Unlisted models are allowed only with the member's own key on, since then they pay. A saved choice that leaves the list, or a custom model after the key is turned off, quietly falls back to the default.
- Maker logos come from Simple Icons (CC0), vendored as SVG paths; makers without one (OpenAI, Z.ai) get a monogram.

## Notifications

- Kinds: invitation, mention (comments and chat), assigned (comment threads), suggestion (your suggestions accepted or rejected), transfer, role, billing. Nobody is notified about their own action.
- Each member sets per kind whether it shows in the app and whether it is emailed. Defaults: mentions, assignments, transfers and billing both; the rest in the app only. Billing always shows in the app. A kind turned fully off is not stored at all.
- Live delivery: one Postgres channel (`texink_user_events`) carries only ids, forwarded by the server to each member's `/me/events` stream (SSE). The stream says `ready` after every (re)connect so the client refetches what it may have missed. No Redis.
- Email is a digest: a job every minute gathers what has waited at least `mail.digest_delay_secs` (default 10 minutes) and is still unread, and sends one email per member (up to 10 items). Read before then means no email.
- Suggestion outcomes are reported by the editor who decides (accept/reject happen in the shared document, not on the server), as counts per author; only editors may report, and only for members of the project. AI suggestions are not reported.
- Each member keeps their newest 500 notifications.
- System banners are published from the CLI (`texink-cli banners publish`) until the admin console exists, reach every open page live, and can be dismissed per browser.

## Zotero

- Connecting uses Zotero's OAuth 1.0a (HMAC-SHA1, checked against RFC 5849's example) and asks for read-only access to the personal library and groups. The resulting API key is stored encrypted like GitHub tokens and deleted on Zotero when the person disconnects. Browser sessions only.
- A project links one library (personal or group), optionally narrowed to a collection's top-level items, and keeps it in one `.bib` file (`zotero.bib` by default). The project reads Zotero with the linking editor's key: linking shares that selection's bibliographic data with the project's editors, who can also search the whole linked library to cite.
- Citation keys are handed out once per item and project and never change: the key pinned in Extra (`Citation Key: …`) when there is one, otherwise the key of Zotero's own BibTeX export, made unique with a, b, c. Renaming an item in Zotero never breaks a `\cite`.
- Items cited from the search stay in the file even when they are outside the linked collection. The file is regenerated on each sync and says so in its header; edits belong in Zotero.
- Refresh: every `zotero.refresh_secs` (default one hour) through the jobs runner, using `If-Modified-Since-Version` so an unchanged library costs one request. Failures back off from 5 minutes, doubling up to a day; a refused key pauses the link until its owner reconnects or someone relinks. On-demand refresh is in the citation dialog.
- The Citation toolbar button opens a dialog that searches the project's `.bib` entries and Zotero together and inserts one `\cite` for everything picked; it offers to add `\bibliography` when the main document has none.

## Printed copies

- Print partner: Lulu's Print API (print on demand with an API, worldwide shipping, paperback, hardcover, coil and saddle-stitch bindings). TexInk is the merchant: the customer pays TexInk through a one-off Stripe Checkout, TexInk's Lulu account pays Lulu. The price is Lulu's quote (printing, fulfillment, shipping, tax) plus `print.markup_percent` (20% by default), rounded up to the cent.
- What gets printed is the project's latest successful PDF at order time. Both the interior and the cover are copied into content-addressed storage when the order is placed, so later edits or expired compile outputs never change an order. The printer downloads them from signed URLs valid 14 days.
- The cover is a standalone LaTeX document drawn with TikZ in the compile sandbox at the exact sheet size Lulu gives for the product and page count (back, spine, front, bleed and board wrap), from five themes with title, subtitle and author. Spine text only when the spine is wide enough. A picture can go on the front: uploaded into the project or generated with AI (saved in `images/`, paid like any generated image), as a full-bleed front with a veil of the theme colour behind the words, or framed above the title. Only PNG and JPEG up to 50 MB; the dialog warns below 150 dpi at the printed size.
- The catalog is a curated subset (4 bindings, 4 sizes, 3 inks, 2 papers, 2 finishes, 4 shipping speeds, up to 50 copies) mapped to Lulu's 27-character product ids. The dialog warns when the PDF's page size differs from the chosen size and offers the matching one.
- Lifecycle: pending payment, then paid on Stripe's signed webhook (processed once), then sent to Lulu (with the order id as external id); Lulu's signed webhooks, or a poll every 5 minutes for orders with no news for 30 minutes, move it to printing and shipped (with tracking). A paid order whose submission fails is retried by the poll, never charged twice. Unpaid orders expire after a day.
- Cancelling: before payment it closes the checkout; after payment and while Lulu still allows cancelling (its production delay, one hour by default) the job is canceled and the payment refunded in full. When Lulu refuses a job, the order is refunded automatically with the reason. Refunds use idempotency keys.
- Ordering needs a signed-in browser session with write access to the project; access tokens cannot order. Delivery addresses are kept on the order (and remembered in the browser for next time).


## Reference pictures for generated images

- `POST /ai/image` takes up to 4 project pictures (PNG, JPEG or WebP, 10 MB each) as `references`; the server reads them from storage and sends them to OpenRouter's `input_references` as data URLs. Paths are checked against the project's files, so a client cannot point the model at another project's blobs. The print dialog lets people upload a reference or pick one from the project, and shows previews of the chosen cover picture and the references.

## Starter templates (S4)

- Templates are files in the repository (`templates/<slug>/template.toml` and `files/`), compiled into the server with `include_dir`, not rows in the database: they change with releases, need review like code, and the landing site reads the same folder at build time. Admin-managed templates can come later if needed.
- Thumbnails and preview PDFs are built ahead of time by `scripts/build-templates.sh` and committed, so the server never compiles to show the gallery and the assets are served with a one-day cache.
- The gallery routes are public (the landing site links to them); creating a project from a template goes through the normal create route with the usual plan limits. `/projects?template=<slug>` opens the gallery on that template after sign-in.
- Templates stick to packages in a standard TeX Live install (no siunitx etc.), and CI installs `lmodern` and `texlive-fonts-recommended` so the e2e can compile them.

## Landing site (L1)

- A separate static site (`apps/landing`, every page prerendered) so it can sit on any static host or CDN at the apex domain while the app lives on its own origin. Build-time settings: `TEXINK_APP_URL` (links into the app), `TEXINK_SITE_URL` (canonical links, sitemap), `TEXINK_API_URL` (plans for the pricing page; optional), `TEXINK_CONTACT_EMAIL`.
- It reads the same `templates/` folder as the server, so the gallery and the app never disagree; "Use this template" links to `/projects?template=<slug>` in the app.
- No testimonials, logos or usage numbers: nothing on the site that we cannot back up. The terms and privacy pages describe what the code does (processors: Stripe, Lulu, OpenRouter, GitHub, Zotero) and need a lawyer's review before launch.

## Paid plans (B1)

- Checkout prices come from `billing.prices` (Stripe price ids per `plan:period`) when set, else inline prices built from the plans table, so a fresh install sells plans without any Stripe dashboard setup. Switching plans inside the Customer Portal needs real price ids; the server maps a price back to its plan, falling back to the subscription metadata.
- One live subscription per workspace: checkout returns 409 while one exists, and every later change (switch, card, cancel) goes through Stripe's Customer Portal rather than screens we would have to keep in sync.
- A failed payment starts a grace period (`billing.grace_days`, default 7) that keeps the plan; the first deadline is kept even if more payments fail. A deleted subscription ends the plan right away; a cancellation keeps it until the period end.
- Stripe has one webhook endpoint; events whose metadata names a print order go to printing, everything else to billing. Events are processed once (stored event ids).
- Team checkout and per-seat prices come with S2; the `billing.seats` job already keeps a team subscription's quantity equal to its member count.

## Teams (S2)

- Team-wide access is stored as ordinary `project_members` rows marked `via_team`, so every route keeps one membership check. `Teams::sync_access` rebuilds them when a member joins or leaves, when a project's team access changes and when a project moves. A direct share wins over the team default and is never overwritten.
- New team projects default to "everyone in the team can edit"; the owner or a team admin changes it in Share. A team template needs members to read it, so turning one on raises "only people invited" to "can view".
- Leaving or being removed takes away every team project; projects the person owned pass to the admin who removed them, or to another admin when they leave. A team always keeps one admin.
- Inviting, templates and the console need the Team plan (`team_features`). Anyone can create a team and see it, so they can start the plan from the team page. Checkout is one seat per member; `billing.seats` and every join or leave keep Stripe's quantity equal to the member count.
- With `auth.management_token`, each new team gets a Zitadel organization with its creator as ORG_OWNER (needed for S3 company sign-in). If Zitadel refuses, the team is not created. Without the token, teams work without an organization.
- Usage by member counts projects and storage they own in the team, AI credits drawn from the team pool and compiles they started, this calendar month. Member emails and last activity are shown to team admins only.
- The audit CSV joins the sharing trail of every team project with team events (joins, roles, settings). Cells starting with `= + - @` are prefixed with `'` so spreadsheets do not run them.

## Company sign-in (S3)

- Domains are proven by a DNS TXT record `_texink-challenge.<domain>` = `texink-verify=<token>`, read over DNS-over-HTTPS (`auth.dns_resolver_url`, Cloudflare by default) so the server needs no resolver library and tests use a fake. A domain can be verified by one team only; public mail domains (gmail.com, outlook.com, example.com, ...) are refused.
- Each verified domain has a policy: join at once, ask an admin (default), or do not suggest. Signed-in users whose verified email is on the domain see the team on their dashboard; joining, approving and adding domains need the Team plan.
- The identity provider (OIDC or SAML) is created in the team's own Zitadel organization through the management API, with auto-linking by email and domain discovery on. TexInk stores only the provider's id, name and public settings, never the client secret.
- "Sign in with your company" asks `/sso/discover?email=` for the team's org and starts the normal sign-in with the scope `urn:zitadel:iam:org:id:<org>`, so Zitadel shows that organization's login.
- The Zitadel management field names were taken from the documented v1/v2 API and are tested against a fake. They need one check on a real Zitadel before launch.
- Custom contract plans for institutions are set from the admin console (D1) rather than a separate flow.

## Admin console (D1)

- The admin console is its own SvelteKit app (`apps/admin`), served by texink-server at `/admin` from `server.admin_dir`. It shares the web client's Zitadel client and stores its session under a separate `admin:` sessionStorage prefix, so an admin tab never mixes with the product tab.
- Admin access is the Zitadel project role `admin` plus a multi-factor `amr` claim on the current token. Personal access tokens can never reach admin routes. The console asks for a fresh sign-in when the second factor is missing.
- Every admin change (ban, credits, plan grants and revocations, plan edits, banners) writes one `admin_audit` row with actor, target and details; the log exports to CSV with spreadsheet formulas defused.
- Statistics come from Postgres only: `user_activity_days` (one row per user per active day, written at sign-in) and `platform_snapshots` (hourly job `admin.snapshot`). Storage counts the size of project files and documents.
- Compile workers report presence every 20 s to `compile_workers`; a worker silent for 90 s shows as offline.

## Audit pass (2026-12-13)

- Read-only tokens are refused on any non-read request in the `CurrentUser` extractor, as a backstop to per-route checks (allowed: compile, compile stop, print quote, collaboration token, which is downgraded to viewer). Tokens cannot revoke tokens.
- Admin route operation ids are prefixed `admin_`; a unit test in `texink-server` fails on any duplicate operation id, because the TypeScript client keys operations by id.
- Stripe subscription changes on a team are written to the team audit trail as `subscription_changed` with no actor. Team admins see the latest 50 entries in Settings (`GET /teams/{id}/audit`).
- `cargo audit`: no vulnerabilities; three unmaintained crates (chrono, humantime, smallstr) without replacements, reviewed and accepted. `pnpm audit --prod`: clean.

## Brand (2026-12-16)

- The logo is the SynapsBranch tile (blue gradient, white branching "S"). Sources: `packages/ui/brand/logo.svg` (colour tile) and `logo-white.svg` (white mark on transparent). `node scripts/build-brand-icons.mjs` renders favicon.ico, apple-touch-icon, 192/512 and maskable PNGs plus `site.webmanifest`, and copies them into the three apps' `static/`. The product name stays TexInk.
- The seven gradient stops are tokens `--brand-1..7` (Tailwind `brand-1..7`, utility `bg-brand-gradient`). Primary is `--brand-5` #4346B9 in light (7.5:1 with white) and `--brand-2` #799BDB in dark (6.9:1 on the background); focus ring `--brand-3`. Neutrals keep a faint tint of the brand hue (oklch hue 275). Code editor themes are left as they are.
- Landing product shots (`apps/landing/static/shots`, `og.png`) are retaken after a visual change: `screens/landing.spec.ts` (LANDING_SHOTS) and `screens/print.spec.ts` (2b-cover-picture), resized to 1600x1000 WebP with ImageMagick. Before/after brand screens: `screens/brand.spec.ts` with BRAND_TAG.

## Lifetime deals

- Three one-time tiers (Solo $69, 1 seat, personal account; Duo $139, 3 seats; Team $249, 10 seats, priority support), sold through Stripe Checkout in payment mode. Prices live in `LifetimeTier` (crates/entitlements); quotas in the custom plans `lifetime_solo|duo|team` (editable on the admin Plans page). Storage 5/15/50 GB per licence, 1,000 AI credits a month per seat; own AI key stays unlimited.
- Licences (`lifetime_licenses`) attach to a workspace. Duo and Team go to a team the buyer runs. Licences on one team stack: highest tier sets the features, seats and storage add up, seats capped at 10. Seats are enforced on team invitations and joins.
- Upgrades pay the difference; the old licence becomes `upgraded` and comes back if the upgrade is refunded. Buyers refund themselves in full for `billing.lifetime_refund_days` (60). Sales stop at `billing.lifetime_cap` (600; upgrades and admin grants don't count).
- Admins grant (free, `source = admin`) and revoke licences, with an optional full, prorated or custom refund on Stripe; both go to the audit log. Refunds made on Stripe's dashboard arrive as `charge.refunded`.

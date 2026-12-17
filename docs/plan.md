# TexInk v2 plan

The ordered list of work items for TexInk v2. Each item names what it depends on. An item is closed only when it works end to end with real data and its tests pass on `main`. This file is also the resume point: after a context reset, read this file and `docs/decisions.md`, find the first open item, and continue.

Status marks: `[ ]` open, `[~]` in progress, `[x]` closed.

## Phase 0. Foundation

- [x] **F1. Monorepo skeleton.** Cargo workspace with every crate from the layout, pnpm workspace with the three apps and four packages, root `justfile`, `texink.example.toml`, `.editorconfig`, rustfmt and clippy settings. Depends on: nothing.
- [x] **F2. Configuration.** `config` crate: one `texink.toml` plus `TEXINK_*` overrides, typed, validated, production mode refuses missing secrets. Every key documented in `docs/config.md`. Depends on: F1.
- [x] **F3. Telemetry.** `telemetry` crate: tracing subscriber (JSON in production), request id layer, Prometheus endpoint, OpenTelemetry OTLP exporter behind config. Depends on: F1.
- [x] **F4. Database.** `db` crate: pool, `sqlx` migrations, UUIDv7 ids, typed repositories; the only crate that holds SQL. `texink-cli migrate` and `seed`. Integration test harness that starts a throwaway PostgreSQL. Depends on: F2.
- [x] **F5. Storage.** `storage` crate over `object_store`: content-addressed blobs by SHA-256, reference counts, presigned PUT with signed size and GET, local disk and S3 backends, orphan sweeper job. Test harness with MinIO or the local backend. Depends on: F2, F4.
- [~] **F6. Server shell.** `texink-server` binary: `--role` flag, module registry, Axum router at `/api/v1`, `/collab`, `/mcp`, `/health`, `/health/ready`, static file serving for built frontends, graceful shutdown, typed errors mapped to stable codes, OpenAPI via `utoipa`. Depends on: F2, F3, F4.
- [x] **F7. Jobs.** `jobs` crate: job table read with `FOR UPDATE SKIP LOCKED`, retries with backoff, scheduled jobs, `LISTEN/NOTIFY` bus between replicas. Depends on: F4.
- [x] **F8. CI.** GitHub Actions pinned by SHA: fmt, clippy `-D warnings`, `cargo test` with PostgreSQL service, pnpm lint, svelte-check, vitest, OpenAPI drift check, secret scanning. Depends on: F1, F6.

## Phase 1. Identity, entitlements, projects

- [x] **A1. Auth.** `auth` crate: Zitadel JWT validation against cached JWKS, user row creation on first request, ban check, personal access token auth (hashed), admin role + second-factor check from token claims. Local fake OIDC issuer for tests. Depends on: F4, F6.
- [x] **A2. Plans and entitlements.** `plan_limits` table seeded from the spec table, subscriptions and manual grants, one `resolve_entitlements` function, stable limit error codes, quota counters, in-process token buckets. Depends on: A1.
- [x] **A3. Workspaces and projects.** Personal workspace, projects CRUD, views (all, owned, shared, archived, trash), search, sort, rename, archive, trash, restore, delete, copy, transfer, move between workspaces. Role matrix (owner, editor, reviewer, viewer) enforced in one place. Depends on: A2.
- [x] **A4. File tree.** Folders, docs, binary files, name rules (unique, 255 bytes), move, rename, delete, uploads by presigned URL with server checks, previews, storage accounting. Depends on: A3, F5.
- [~] **A5. Ingest.** Zip import with all validation limits and main-document detection, Markdown import through pandoc in the sandbox, zip download of project and of a version. Depends on: A4, K2 (pandoc runs in the compile sandbox), R4 (version zip).

## Phase 2. Frontend base

- [x] **W1. Shared packages.** `ui` (Tailwind + shadcn-svelte, light and dark), `api-client` generated from OpenAPI, OIDC PKCE client with bounded refresh, fetch timeouts. Depends on: F6, A1.
- [x] **W2. Web app shell and dashboard.** Sign-in flow, dashboard with every project action, invitations list, account pages (profile, security link-out to Zitadel, preferences, tokens, plan and usage, deletion). Depends on: W1, A3.
- [x] **W3. Editor package.** CodeMirror 6 LaTeX language, folding, matching, outline, autocompletion sources, action registry with toolbar, palette and shortcuts, visual mode, formula editor (MathLive), table generator, Markdown to LaTeX, package manager, preferences. Depends on: W1.
- [x] **W4. Editor screen.** Three resizable columns, file tree with drag and drop, search, PDF panel with pdf.js, log panel, side panel frame. Depends on: W2, W3, A4.
- [x] **W5. Spellcheck.** Hunspell WASM in a worker, en and fr dictionaries, LaTeX-aware extraction, personal dictionary. Depends on: W3.
- [x] **W6. Responsive layout.** (sami, 2026-12-12) Phone and tablet layouts, every panel (files, editor, PDF, review, assistant) collapsible and reopenable, touch-friendly targets. Depends on: W4. Done: activity bar with collapsible side panel, PDF and log; assistant opens as a column; one panel at a time with a bottom bar under 1024px; toolbar moves what does not fit into a More menu; app-wide visual audit (before/after shots in project files, screenshots/audit).
- [x] **W7. Icons.** (sami) No generic AI sparkle icons: a specific icon for the assistant and each AI action. Depends on: W1. Done: pen-nib icon for the assistant and AI, lightbulb for Explain, wrench for Fix; no sparkles anywhere.

## Phase 3. Collaboration

- [x] **C1. Collab server.** `collab` crate: `yrs` document per project, y-sync + awareness over one socket per tab, TexInk event channel, short-lived collab tokens bound to user, project and role, update log batching, snapshots, compaction, eviction. Depends on: A3, F7.
- [x] **C2. Multi-replica.** Document lease rows, socket relay to the owner replica, lease expiry and rebuild, live role change and removal. Yjs (Node) <-> `yrs` cross-implementation test with reconnect and concurrent edits. Depends on: C1.
- [x] **C3. Collab client.** `collab-client` package: provider, reconnect with backoff, offline buffer, presence, follow mode, connection banner. Depends on: C1, W3.

## Phase 4. Compilation

- [x] **K1. Log parser.** `latex-log` crate: port of the v1 parser with fixtures (LaTeX, BibTeX, Biber). Depends on: F1.
- [~] **K2. Compiler worker.** `texink-compiler`: dial-out connection with worker key, slots, manifest fetch by hash, per-project cache, latexmk run, sandbox tier detection and drivers (gVisor, bwrap, plain), presigned upload, stop and cache clear. TeX Live 2026 image hardening. Depends on: F5.
- [x] **K3. Scheduler.** `compile` crate: queue table, deficit round robin by account weight, concurrency per plan, replace-waiting rule, one compile per project, warm-worker affinity, freshness flush before compile, results pushed to editors, output expiry. Depends on: K1, K2, C1, A2.
- [x] **K4. SyncTeX.** `synctex` crate and both jump directions in the editor. Depends on: K3, W4.
- [~] **K5. Sandbox suite.** `tests/sandbox/` malicious documents run in CI against the compiler image; texcount, pandoc and figure previews through the same sandbox. Depends on: K2.

## Phase 5. Review and history

- [x] **R1. Comments.** Anchored threads, replies, resolve, reopen, assign, mentions, edit and delete, review panel. Depends on: C1, W4.
- [x] **R2. Suggestions.** Suggest mode, reviewer forced into it, accept and reject one, selection or all, discussion per suggestion. Depends on: R1. Done ahead of R1 because AI agent edits arrive as suggestions; per-suggestion discussion comes with R1 comments.
- [x] **R3. Chat.** Project chat with history, mentions, unread counters. Depends on: C1. Done: one conversation per project (Chat tab), live delivery as `chat` events, @mentions, per-member read markers with unread and mention counts on the Chat tab and the phone bar, a "New messages" line, edit own, delete own or as owner, paging back through history, per-account rate limit.
- [x] **R4. History.** Automatic versions, labels, diffs, restore file and project, version zip, activity feed, history depth by plan. Depends on: C1, A4. Done: automatic versions after 2 minutes idle or 30 minutes of editing, labels, changes and line diffs against the previous version or now, restore of a file or the whole project (saved as versions before and after), version zip, activity feed, plan depth applied when reading.

## Phase 6. Sharing and teams

- [x] **S1. Sharing.** Email invitations, role links, public view link, leave, live role change, email privacy, collaborator limits, sharing audit trail. Depends on: A3, C2.
- [x] **S2. Teams.** Zitadel organizations, team workspace, seats, team roles, team access setting, team templates, shared pools, usage by member, team admin console, CSV export. Depends on: S1, B1. Done: teams with admins and members, email invitations, team access per project (kept as `via_team` member rows), team templates, usage by member, console (projects by state, AI switch, audit CSV), per-seat Team plan through Stripe with seats synced, one Zitadel organization per team when `auth.management_token` is set.
- [x] **S3. Institutions.** SAML/OIDC IdP connection through Zitadel, domain verification, auto invitations and join requests, custom contract plans. Depends on: S2. Done: DNS TXT domain verification, join policies (join at once, ask an admin, off), join requests, team suggestions on the dashboard, one OIDC or SAML provider per team registered in the team's Zitadel organization, "Sign in with your company" via `/sso/discover`. Custom contract plans move to D1 (set from the admin console).
- [x] **S4. Templates.** Template gallery data, thumbnails and PDF previews, create from template. Depends on: A5, K3.

## Phase 7. Billing and notifications

- [x] **B1. Billing.** `billing` crate: Checkout, Customer Portal, verified idempotent webhooks, subscriptions table, cancellation at period end, grace period, per-seat sync, manual grants. Stripe fake server for tests. Depends on: A2.
- [x] **P1. Printed copies.** (Added by sami.) Print button: binding (paperback, hardcover, spiral, booklet), size, ink, paper, finish, copies, cover drawn from a theme in the sandbox, delivery address and speed, live price; Stripe Checkout; printing and delivery by Lulu; orders page with progress, tracking, cancel with refund; status webhooks, poll job, automatic refund when the printer refuses. See decisions, "Printed copies".
- [x] **N1. Notifications.** In-app center with real-time delivery, email via SMTP with mention digests, per-type preferences, live system banners. Depends on: C1, F7.

## Phase 8. AI and integrations

- [x] **I1. AI core.** `ai` crate: OpenRouter streaming client, model routing from config, credit ledger debited in the same transaction as usage, rate limits, account and team AI switch, OpenRouter fake for tests. Depends on: A2.
- [x] **I2. Assistant and agent.** Conversations, project tools, quick actions, edits as suggestions, compile-fix loop, figures with sandbox preview, image generation with quota. Depends on: I1, R2, K3. Done: assistant panel, conversations, agent with list/read/search/edit/write/compile/find_package tools, trial compiles, compile-fix loop, edits as suggestions, figures with a sandboxed preview (Draw a figure), generated images saved in `images/` with a monthly quota (Generate an image).
- [x] **I2b. Agent panel like Claude in VS Code.** (sami, 2026-12-12) Chat built on an established Svelte AI library (AI SDK `@ai-sdk/svelte` Chat over the UI message stream protocol), prompt box with file and selection chips, @-mentions of files, mode picker (Ask, Agent live, Suggest), tool steps as compact rows with diffs, history list, stop and queue. Agent mode writes live into the document while the user watches, each turn undoable in one step (sami chose this over suggestions). Depends on: I2. Done, including @-mentions of files in the prompt (the files go with the message as tagged data).
- [x] **I3. MCP.** Streamable HTTP MCP server with every tool and file resources, token scopes and per-token rate limits. Depends on: A1, R2, K3.
- [x] **I4. GitHub.** GitHub App, link repo and branch, push, pull with version, changes view, file-by-file conflict resolution, webhook marking behind, encrypted tokens. Depends on: R4.
- [x] **I7. Choose AI models.** Per-member model for the assistant, quick edits and images from a configured list with maker logos (any OpenRouter model with one's own key); model switch in the assistant's prompt box; icons in the account navigation and menu.
- [x] **I6. Bring your own AI key.** (Added by sami.) A member's own OpenRouter key, checked and stored encrypted, pays for their AI calls instead of credits; account page to add, test, turn off and delete it. See decisions, "Bring your own AI key".
- [x] **I5. Zotero.** OAuth, library and collection pick, `.bib` sync with stable keys, scheduled refresh with backoff, citation search. Depends on: A4, W3.

## Phase 9. Admin and landing

- [x] **D1. Admin API and console.** Overview, users, projects, organizations, AI, workers, plans, banners, audit log with CSV, statistics. Depends on: A2, K3, I1, N1. Done: `crates/admin` (routes under `/api/v1/admin/*`, every route needs the `admin` role plus a second factor, every change is written to `admin_audit`), `apps/admin` (SvelteKit console served at `/admin` from `server.admin_dir`), compile workers report presence to `compile_workers`, daily active users from `user_activity_days`, hourly `admin.snapshot` job, `banners.watch` announces scheduled banners. Tests: `crates/texink-server/tests/admin.rs`, `tests/e2e/specs/admin.spec.ts`, screens `tests/e2e/screens/admin.spec.ts`.
- [x] **D2. Finance back office (phase 1).** Local Stripe copy (webhooks + import + event replay), MRR/ARR, movements, churn, NRR/GRR, LTV, cohorts, dunning, cash and fees, revenue by plan/country; Payments lists with refunds and retries; subscription actions (plan, seats, cancel, resume, free days, coupon, pause); customer Billing and Timeline; "Today" home with the to-do list. Done: `crates/api/src/finance.rs`, `crates/db/src/finance.rs`, `crates/admin/src/{finance,metrics}.rs`, job `finance.sync`; tests `crates/texink-server/tests/finance.rs`, screens `tests/e2e/screens/finance.spec.ts` (fake Stripe `POST /_test/seed`). Next phases (support inbox, CRM, analytics) are in the back office plan.
- [x] **D3. Support back office (phase 2).** Support inbox for questions from the app's Help button and emails to the support address (Resend inbound), answers by email with Reply-To so replies thread back, internal notes in conversations, notes on customers and workspaces (pinned notes show on their conversations), read-only "view as customer" (time-limited token, reason in the audit log, banner in the app, nothing can be changed, no presence shown), "Customers waiting" on Today, Support and Notes tabs on a user. Done: `crates/api/src/{support.rs,routes/support.rs}`, `crates/admin/src/support.rs`, `crates/db/src/support.rs`, `crates/integrations/src/resend.rs`; tests `crates/texink-server/tests/support.rs`, `tests/e2e/specs/support.spec.ts`, screens `tests/e2e/screens/support.spec.ts` (fake Resend `tests/e2e/fake-resend.mjs`). Next phase (CRM) is in the back office plan.
- [x] **D4. Customer relationship back office (phase 3).** Saved segments (plan, paying, health, activity, sign-up age, news consent, email domain, billing country, cancelling, waiting on support) with live preview and CSV export; campaigns to a segment (opt-in only, test send, count re-checked at send, stop while sending, unsubscribe link and List-Unsubscribe); automatic emails with editable texts; account health score (hourly) with reasons; NPS question in the app (after 14 days, every 90 days) and Feedback page (NPS by month, comments, cancel reasons and outcomes, feature requests); cancel flow with reason and a pause or discount offer; email preferences in the account and on a no-sign-in link page; Relationship tab and health badge on a user; "Paying customers at risk" on Today; support categories. Done: `crates/db/src/crm.rs`, `crates/api/src/{crm.rs,routes/crm.rs}`, `crates/admin/src/crm.rs`; tests `crates/texink-server/tests/crm.rs`, `tests/e2e/specs/crm.spec.ts`, screens `tests/e2e/screens/crm.spec.ts`.
- [x] **L1. Landing site.** Prerendered home, pricing from the plans API at build time, template gallery and pages, legal pages, metadata, sitemap, robots. Depends on: A2, S4.

## Phase 10. Delivery

- [x] **X1. Images and deploy.** `server` and `compiler` Dockerfiles for amd64 and arm64, `deploy/compose` (server, compilers, PostgreSQL, Zitadel, Caddy, MinIO), `deploy/paas`, Helm chart with queue-wait autoscaler, `infra/` Terraform. Depends on: K2, F6. Done: `images/server.Dockerfile` (server, CLI, web app, admin console; built, started and probed in `images.yml`, pushed from main), `deploy/compose` (validated with `docker compose config`), `deploy/paas/README.md`, `deploy/helm/texink` (KEDA scales workers on the oldest queued compile's wait, read from PostgreSQL; daily backup CronJob; `helm lint` clean), `infra/hetzner` (one machine with Docker and a data volume; `terraform validate` clean). The images are built for amd64 in CI; the Dockerfiles also build on arm64 (`docker buildx build --platform linux/arm64`).
- [x] **X2. Backups.** Encrypted `pg_dump` to a separate bucket via `texink-cli`, restore test in CI. Depends on: F4, F5. Done: `texink-cli backup create|list|verify|restore|prune` (`crates/texink-cli/src/backup.rs`: AES-256-GCM in 1 MiB frames, STREAM nonces so cuts and reordering fail), `[backup]` config with its own key and storage, `scripts/backup-drill.sh` run in CI (backup, restore into a fresh database, compare counts).
- [ ] **X3. v1 import.** `texink-cli import-v1` with fixture tests and the page-count verification pass. Depends on: A3, A4, C1, R1 to R4, S1, I1.
- [ ] **X4. End-to-end journeys.** Every Playwright journey from the definition of done, against `deploy/compose`. Depends on: everything above.
- [x] **X5. Performance.** k6 load tests, memory and latency targets, results in `docs/performance.md`. Depends on: C2, K3. Done: `tests/load` (`measure.mjs` with Yjs clients, `api.js` for k6); every target met; found and fixed a 40 ms Nagle delay on collaboration sockets (TCP_NODELAY).
- [x] **X6. Documentation.** `README.md`, `docs/deploy.md`, `docs/config.md`, `docs/security.md` complete and accurate. Depends on: X1. Done: deploy guide opens with the pieces, topologies (compose, Helm, PaaS) and step-by-step one-machine setup, upgrades, backups and the admin console; Zitadel redirect URIs spelled out; image names corrected.

## Known blockers

- The v1 repositories (`texink-platform`, `texink-texlive-images`, `texink-templates`, `texink-infra`, `texlinklandingpage`) are not readable from the build environment. Until they are, the editor package, log parser fixtures, sandbox cases, templates and TeX Live image hardening are written from this document alone, and the log parser fixtures are new.

## Notes on open items

- K5: the suite (12 cases) passes on the gVisor, namespace and plain tiers and runs in CI on all three (gVisor pinned by version and SHA-512). Figure previews (I2) compile through the same sandbox as any build. Still open: texcount and pandoc through the sandbox, which land with the features that use them (A5 Markdown import, W word count, I2 figures).

- K4: the `synctex` crate (checked against the `synctex` command-line tool on a real pdfTeX file) and the forward and inverse API routes are done; both jump directions work in the editor (Ctrl/Cmd+click a line, double-click the PDF), proven by the browser tests.

- K2: the worker, protocol, per-project cache, namespace and plain sandbox tiers, time limit and stop are done and tested with real latexmk. The gVisor tier is done (see K5); hardening the TeX Live 2026 image comes with the compiler image in D1.

- K1: the v1 parser and its fixtures are not readable here, so `latex-log` was written fresh and tested against real pdfTeX, BibTeX and Biber logs generated from documents in `crates/latex-log/tests/fixtures` (`regen.sh` rebuilds them). The v1 fixtures get added when the v1 repositories are attached.

- A5: zip import (limits, traversal, symlinks, ratio, root stripping, main document and compiler detection), zip download and project copy are done. Markdown import waits for the sandbox (K2) and version zips for history (R4).

- A4: closed. Image and PDF previews in the tree are UI work in W4 (the API returns a typed download URL).


- A3: closed (create-from-template landed with S4); the dashboard invitations list landed with S1.

- A1: closed. The fake OIDC issuer for browser tests comes with X4. Banned users on open sockets are closed (C1).
- A2: closed. Usage counters land with the features they count (storage A4, compiles K3, credits I1); each feature applies its own rate-limit bucket.

- F6: health, readiness, metrics, OpenAPI, request ids, timeouts, security headers, static SPA serving and graceful shutdown are done; `/collab` is mounted (C1); `/mcp` is mounted (I3).
- F8: Rust checks with PostgreSQL, OpenAPI drift and secret scanning run; a `web` job runs prettier, `pnpm -r check/lint/test` and a schema.d.ts drift check.
- C3: `@texink/collab-client`: provider for `/collab` (sync, TexInk events, `save`/`saved`, role changes), reconnect with jittered exponential backoff and a fresh token, stop on 4403/refused token, reload on 4400, wait while offline, IndexedDB offline buffer per user and project (cleared on sign-out), presence with file and cursor, follow mode, CodeMirror binding. Unit tests run against an in-memory server speaking the same frames; the browser tests cover the real server.
- Packages (requested as a top priority): TeX Live catalog (`crates/texlive`, `tex_packages` table, `texink-cli packages import`, `/api/v1/tex-packages` search, providing and detail), catalog search with one-click add in the package dialog, and missing-package hints with a fix button in the log are done and covered by browser tests. The TeX Live 2026 image (scheme-full, hardened) and the compiler image are written and built, smoke-compiled with three engines and sandbox-tested in the `images.yml` workflow. `\usepackage{` completion offers every `.sty` in the catalog after two letters (the common-package list stays offline-capable).
- I1: `texink-ai` (OpenRouter SSE client, quick-action prompts with marked data tags, billing), `ai_credit_balances`/`ai_usage`/`ai_credit_grants`, payer and switch rules, `GET /projects/{id}/ai` and `POST /projects/{id}/ai/quick`, rate-limited by the `ai` bucket; tested against fakes in Rust and in the browser. Quick actions already ship in the editor (AI menu: ask, rephrase, shorten, translate, continue, table; log: explain, fix with AI) with an accept/discard review. Admin grants exist in the repository; the admin routes come with D1, the team switch route with S2. Next: R2 suggestions, then I2 (assistant panel and the compile-fix agent).
- W4: the project page is the editor: resizable columns (files/outline/search, editor with toolbar, PDF over log), file tree with keyboard use, create, rename, move by drag and drop, delete and upload, project-wide search in the live documents, pdf.js viewer with zoom and SyncTeX, log panel with filters and jump to line, command palette, table/formula/Markdown/package dialogs, connection banner, people avatars with follow. The comments/chat side panel arrives with R1/R3, which fill it. The browser tests run a real compile worker.
- W3: `@texink/editor` (framework-free, used by W4): own Lezer LaTeX grammar (highlighting, folding of environments and sections, `\begin`/`\end` matching, outline), completion (commands, environments, packages, labels, bib keys, files via a `projectIndex` facet), one action registry for toolbar, palette search and shortcuts, settings compartments (font, size, line height, five light/dark themes, vim/emacs, wrapping), visual mode (decorations only; MathLive typesets formulas), formula editor helpers plus a lazily loaded MathLive field, table generator (booktabs/ruled/plain, parse back, paste from spreadsheets), Markdown to LaTeX, package manager. Unit tested in jsdom; the MathLive field and the toolbar UI are exercised in the browser with W4.
- W2: `apps/web` (SvelteKit 3 SPA served by texink-server with a hash-based CSP): sign-in/out, dashboard (views, workspace filter, sort, search, blank project with starter `main.tex`, zip import, rename, copy, archive, trash, restore, delete, move, leave, zip download), project page with files and settings, account pages (profile, security link-out, preferences, plan and usage, tokens, deletion). Proven by Playwright against the real server and a fake OIDC provider (`tests/e2e`, run in CI). Moved to the items that add their APIs: the invitations list and ownership transfer picker (S1, members), create from template (S4); the project page becomes the editor in W4.
- W1: `@texink/ui` (shadcn-svelte style on bits-ui 2, Tailwind 4, light/dark via mode-watcher), `@texink/api-client` (openapi-fetch, timeouts, bearer + one refresh retry, OIDC PKCE session with bounded single-flight refresh), `GET /api/v1/client-config` for the issuer, client id and scopes.
- S4: nine starter templates in `templates/` (article, conference paper, thesis, lab report, problem set, book, CV, letter, presentation), previews built by `scripts/build-templates.sh` and committed. The server embeds them (public `GET /templates`, detail, thumbnail, preview PDF; `template` on project creation); the dashboard's "From a template" gallery and `?template=` links. Proven by `crates/texink-server/tests/templates.rs` and `tests/e2e/specs/templates.spec.ts`.
- L1: `apps/landing`, a fully prerendered SvelteKit site (adapter-static): home with product shots, pricing (plans read from `TEXINK_API_URL` at build time, with a built-in fallback), template gallery and one page per template (thumbnail, PDF preview, "Use this template" into the app), terms, privacy, sitemap, robots, Open Graph tags. Product shots come from `tests/e2e/screens/landing.spec.ts` (`LANDING_SHOTS=<dir>`), converted to WebP.

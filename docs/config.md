# Configuration

TexInk reads defaults, then `texink.toml` (path set by `--config` or `TEXINK_CONFIG`), then environment variables. An environment variable is `TEXINK_` followed by the key path in capitals with `__` between levels, such as `TEXINK_DATABASE__URL`. Unknown keys are rejected. In `production` mode the server refuses to start when a required secret is missing.

| Key | Default | Required in production | Meaning |
|---|---|---|---|
| `mode` | `development` | | `development` or `production` |
| `server.bind` | `127.0.0.1:8080` | | Listen address |
| `server.public_url` | `http://localhost:8080` | | Public origin of the installation |
| `server.internal_url` | `http://<bind>` | | URL other servers use to reach this one; collaboration sockets are relayed to the server that owns a live document |
| `server.web_dir` | none | | Directory of the built web app served at `/` |
| `server.admin_dir` | none | | Directory of the built admin console served at `/admin`. Admins need the `admin` role in Zitadel and must sign in with a second factor; register `<public_url>/admin/auth/callback` as a redirect URI on the web client |
| `server.request_timeout_secs` | `30` | | Request timeout |
| `server.shutdown_grace_secs` | `20` | | Time allowed to drain on shutdown |
| `database.url` | local `texink` database | yes | PostgreSQL connection URL |
| `database.max_connections` | `20` | | Pool size, at least 1 |
| `database.acquire_timeout_secs` | `5` | | Wait for a pooled connection |
| `storage.backend` | `local` | | `local` or `s3` |
| `storage.local_path` | `.data/blobs` | | Root of the local backend |
| `storage.s3.bucket` | empty | with `s3` | Bucket name |
| `storage.s3.region` | empty | | Region |
| `storage.s3.endpoint` | none | | Endpoint for S3-compatible services |
| `storage.s3.access_key_id` | empty | with `s3` | Access key |
| `storage.s3.secret_access_key` | empty | with `s3` | Secret key |
| `storage.s3.force_path_style` | `false` | | Path-style URLs (MinIO, SeaweedFS) |
| `auth.issuer` | `http://localhost:8081` | yes | Zitadel issuer URL |
| `auth.audiences` | empty | yes | Accepted token audiences (Zitadel project id) |
| `auth.web_client_id` | empty | yes | OIDC client id of the web app (PKCE, no secret) |
| `auth.jwks_cache_secs` | `600` | | Signing key cache lifetime |
| `auth.management_token` | empty | secret | Zitadel service user token (IAM_ORG_MANAGER); gives every team its own organization |
| `auth.management_url` | `auth.issuer` | | Zitadel API address for management calls |
| `auth.dns_resolver_url` | Cloudflare DoH | | DNS-over-HTTPS (JSON) resolver that checks team domain TXT records |
| `compile.worker_key` | empty | yes, 32+ chars | Key compile workers present |
| `ai.openrouter_api_key` | empty | yes | OpenRouter API key |
| `ai.openrouter_base_url` | OpenRouter API | | OpenRouter base URL |
| `ai.small_model` | see example | | Model for short operations |
| `ai.large_model` | see example | | Model for the editing agent |
| `ai.image_model` | see example | | Model for generated images |
| `billing.stripe_secret_key` | empty | yes | Stripe secret key |
| `billing.stripe_webhook_secret` | empty | yes | Stripe webhook signing secret |
| `billing.stripe_api_url` | `https://api.stripe.com` | | Stripe API base (tests) |
| `billing.prices` | empty | | Stripe price ids by `<plan>_<monthly\|annual>`; needed for plan changes in the Customer Portal |
| `billing.currency` | `usd` | | Currency of plans charged inline (no price id) |
| `billing.grace_days` | `7` | | Days a plan holds after a failed payment |
| `billing.lifetime_cap` | `600` | | Most lifetime licences sold; `0` closes the lifetime offer |
| `billing.lifetime_refund_days` | `60` | | Days a lifetime licence can be refunded in full by its buyer |
| `print.client_key` | empty | | Lulu Print API client key; empty turns printing off (Stripe is needed too) |
| `print.client_secret` | empty | when printing is on | Lulu client secret; also verifies Lulu's webhooks |
| `print.api_url` | `https://api.lulu.com` | | Lulu API base (`https://api.sandbox.lulu.com` for the sandbox; tests) |
| `print.markup_percent` | `20` | | Added to Lulu's price (printing, shipping and tax) |
| `print.currency` | `usd` | | Currency of Lulu's prices and of the Stripe payment |
| `github.app_slug` | empty | when GitHub is on | URL name of the TexInk GitHub App |
| `github.client_id` | empty | | OAuth client id of the App; empty turns GitHub sync off |
| `github.client_secret` | empty | when GitHub is on | OAuth client secret of the App |
| `github.webhook_secret` | empty | when GitHub is on | Secret that signs the App's webhooks |
| `github.api_url` | `https://api.github.com` | | REST API base (GitHub Enterprise, tests) |
| `github.web_url` | `https://github.com` | | Web base for sign-in and App pages |
| `zotero.client_key` | empty | | OAuth client key of the TexInk application on zotero.org; empty turns Zotero off |
| `zotero.client_secret` | empty | when Zotero is on | OAuth client secret of that application |
| `zotero.refresh_secs` | `3600` | | Seconds between scheduled refreshes of a linked project's `.bib` |
| `zotero.api_url` | `https://api.zotero.org` | | Web API base (tests) |
| `zotero.web_url` | `https://www.zotero.org` | | OAuth base (tests) |
| `mail.transport` | `file` | `smtp` in production | `smtp`, or `file` to write `.eml` files (development, tests) |
| `mail.smtp_url` | empty | with `smtp` | `smtps://user:pass@host:465` or `smtp://user:pass@host:587?tls=required` |
| `mail.from` | `TexInk <no-reply@localhost>` | | Sender of invitations and notices |
| `mail.file_dir` | `.data/mail` | | Where the `file` transport writes messages |
| `mail.timeout_secs` | `10` | | SMTP timeout |
| `support.address` | empty | for email support | Support address shown to customers and used as Reply-To on answers, such as `support@tex.ink` |
| `support.inbound_secret` | empty | for email support | Resend webhook signing secret (`whsec_...`) for `email.received`; empty turns inbound email off |
| `support.resend_api_key` | empty | for email support | Resend API key used to fetch received emails |
| `support.resend_api_url` | `https://api.resend.com` | | Resend API base URL |
| `support.notify_email` | empty | | Team address told about new conversations |
| `crm.lifecycle_emails` | `true` | | Sends the automatic emails (welcome, payment failed...) |
| `crm.retention_coupon` | empty | | Stripe coupon offered to people cancelling because of price |
| `crm.retention_offer` | empty | | How that offer is described to them |
| `crm.pause_months` | `2` | | Months of pause offered instead of cancelling; 0 turns it off |
| `security.encryption_key` | empty | yes | Base64 32-byte key for tokens at rest |
| `backup.key` | empty | for backups | Base64 32-byte key that encrypts backups; keep a copy outside the installation |
| `backup.keep_days` | `30` | | Backups older than this are removed after each new one (the newest always stays) |
| `backup.storage.*` | local `.data/backups` | | Where backups go, same keys as `storage.*`; use a separate bucket |
| `backup.pg_dump`, `backup.pg_restore` | `pg_dump`, `pg_restore` | | Programs used, at least the database's major version |
| `telemetry.log_filter` | `info` | | `tracing` filter; `RUST_LOG` wins |
| `telemetry.log_format` | `pretty` | | `pretty` or `json` |
| `telemetry.otlp_endpoint` | none | | OTLP/HTTP (protobuf) collector base URL, such as `http://otel-collector:4318`; spans go to `<url>/v1/traces`. Unset disables trace export. |

## Command-line flags

- `texink-server --role <api|collab|compile|mcp|jobs|all>`: modules this process runs, comma separated (default `all`).
- `texink-server --migrate` (or `TEXINK_MIGRATE=true`): apply pending migrations at startup.
- `texink-server --print-openapi`: print the OpenAPI document and exit.
- `texink-cli migrate`, `migrate-status`, `seed` (development only).

## Compile worker (`texink-compiler`)

The worker is configured by flags or environment variables.

| Flag | Variable | Default | Meaning |
|---|---|---|---|
| `--server-url` | `TEXINK_COMPILER_SERVER_URL` | required | Base URL of a TexInk server |
| `--key` | `TEXINK_COMPILER_KEY` | required | Worker key configured on the server |
| `--name` | `TEXINK_COMPILER_NAME` | host name | Name shown in the admin console |
| `--slots` | `TEXINK_COMPILER_SLOTS` | `2` | Compiles run at the same time |
| `--cache-dir` | `TEXINK_COMPILER_CACHE_DIR` | `/var/cache/texink` | Per-project caches |
| `--sandbox` | `TEXINK_COMPILER_SANDBOX` | `auto` | `auto`, `namespaces` or `plain` |
| `--memory-mib` | `TEXINK_COMPILER_MEMORY_MIB` | `4096` | Address-space limit per compile |


Workers dial the server at `<server-url>/internal/worker`; that route exists only on servers running the `compile` role with `compile.worker_key` set. Point `--server-url` at the compile servers' internal address (it may be a load balancer over them); keep `/internal/` off the public internet. A worker that loses its connection reconnects, and its unfinished compiles are queued again.

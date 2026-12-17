# Deploying TexInk

This guide takes an installation from nothing to running: pick a topology,
set up sign-in, then the optional services (email, AI, payments, GitHub,
Zotero, printing). Every setting is listed in `docs/config.md`.

## Pieces

- **Server** (`ghcr.io/<owner>/tex.ink/server`, `images/server.Dockerfile`):
  the API, collaboration sockets, compile scheduler, background jobs, the web
  app at `/` and the admin console at `/admin`. It also carries `texink-cli`.
  Several servers can run side by side; they coordinate through PostgreSQL.
- **Compile workers** (`ghcr.io/<owner>/tex.ink/compiler`): TeX Live 2026
  in a sandbox. They dial out to a server, so they need no open port.
- **PostgreSQL 16 or later**: the only database (no Redis, no queue).
- **Zitadel v4**: sign-in, two-step verification, company sign-in.
- **Object storage**: a local volume, or any S3-compatible service.

## Choose a topology

| Topology | Files | When |
| --- | --- | --- |
| One machine | `deploy/compose`, optionally `infra/hetzner` | Up to a few hundred active writers; the simplest to run |
| Kubernetes | `deploy/helm/texink` | Several servers, workers that scale with the queue |
| Container platform | `deploy/paas/README.md` | The server on a PaaS, workers on virtual machines |

### One machine (Docker Compose)

1. Get a Linux machine with Docker (or run `infra/hetzner`, which creates one
   with Docker and a data volume, and checks out this repository in
   `/opt/texink`). Point DNS for your domain and `auth.<domain>` at it.
2. In `deploy/compose`, copy `.env.example` to `.env` and
   `texink.env.example` to `texink.env`, and fill in every value marked
   CHANGE (`openssl rand -base64 32` makes keys; the Zitadel master key is
   exactly 32 characters: `openssl rand -hex 16`).
3. `docker compose up -d postgres zitadel-api zitadel-login caddy`, then sign
   in at `https://auth.<domain>/ui/console` as `admin` with
   `ZITADEL_ADMIN_PASSWORD`, and follow "Zitadel" below. Put the project id
   and client id in `texink.env`.
4. `docker compose up -d`. The server applies migrations at start. Load the
   package catalog once: `docker compose exec server texink-cli packages import
   https://mirror.ctan.org/systems/texlive/tlnet/tlpkg/texlive.tlpdb.xz`.
5. Schedule backups (see "Backups"), for example a daily cron entry:
   `cd /opt/texink/deploy/compose && docker compose exec -T server texink-cli backup create`.

Add compile workers with `docker compose up -d --scale compiler=3`, or run
the `compiler` service alone on other machines with
`TEXINK_COMPILER_SERVER_URL=https://<domain>`.

### Kubernetes (Helm)

Create a Secret named `texink` with the `TEXINK_*` settings (database URL,
auth, `TEXINK_COMPILE__WORKER_KEY`, keys, SMTP, backups), then:

```sh
helm install texink deploy/helm/texink \
  --set publicUrl=https://tex.example.org --set ingress.host=tex.example.org
```

Compile workers use the namespace sandbox by default (nodes need
unprivileged user namespaces); `compiler.runtimeClassName` can wrap the
worker pods in a gVisor or Kata RuntimeClass as an extra layer. With
`autoscaling.enabled=true` and [KEDA](https://keda.sh) installed, workers
scale on how long the oldest queued compile has waited (read from
PostgreSQL), between `autoscaling.minReplicas` and `maxReplicas`. A CronJob
runs the daily backup.

## Upgrades

Take a backup first (`texink-cli backup create`), pull the new images and
restart. The first server to start applies migrations under a lock; the others
wait for it. Some migrations change tables older servers use, so replace all
servers together rather than one by one (a short pause in service, open
editors reconnect on their own). Workers can be replaced at any time: on
SIGTERM a worker takes no new builds and finishes the running ones first.

## Backups

`texink-cli backup create` dumps PostgreSQL with `pg_dump`, encrypts it with
`backup.key` (AES-256-GCM) and stores it in `backup.storage`, then removes
backups older than `backup.keep_days` (the newest always stays). Use a bucket
in another account or region than the files, and keep a copy of
`backup.key` somewhere else: without it a backup cannot be restored.

- `texink-cli backup list` and `texink-cli backup verify <name>` (decrypts it
  and checks `pg_restore` can read it).
- `texink-cli backup restore <name> --to <database url>` restores into
  another database, for drills; `--yes` without `--to` replaces the
  configured database (stop the servers first).
- `scripts/backup-drill.sh` does a full backup and restore round trip; CI runs
  it on every change.

Files in object storage are content-addressed and never changed in place;
back them up with the provider's versioning or replication.

## Admin console

The console is at `<public_url>/admin` (served from `server.admin_dir`; the
server image sets it). In Zitadel, grant the project role `admin` to the
operators, and require two-step verification for them: the console refuses a
sign-in without it. Every change made there is in its audit log.

## Zitadel (identity)

TexInk uses a self-hosted Zitadel v4 instance as its identity provider.

1. Create a project named TexInk. Its project id is the token audience: set `auth.audiences = ["<project id>"]`.
2. In the project, create a role with key `admin`. Users granted this role can open the admin console, provided they signed in with a second factor.
3. Create a web application of type "User Agent" with authentication method PKCE. Redirect URIs: `<public_url>/auth/callback` and `<public_url>/admin/auth/callback`; post-logout URIs: `<public_url>/` and `<public_url>/admin/`. Its client id goes in `auth.web_client_id`.
4. In the application's token settings, choose **JWT** as the access token type and enable **User roles inside ID token / access token** and **User info inside ID token**. Zitadel's access tokens carry the roles (`urn:zitadel:iam:org:project:roles`) but no profile and no `amr`, so the web app and the admin console send their ID token in an `x-id-token` header beside the access token; the server checks it (same issuer and keys, audience the web client id, same subject) and reads `email`, `email_verified`, `name`, `picture` and `amr` from it. Requests without it (collaboration sockets, personal access tokens) keep the stored profile. TexInk never calls Zitadel per request.
5. Set `auth.issuer` to the instance URL. TexInk reads `/.well-known/openid-configuration`, caches the signing keys for `auth.jwks_cache_secs`, and refetches them when a token names an unknown key (at most every 30 seconds).

Required settings: `auth.issuer`, `auth.audiences`.

Teams (optional but needed for company sign-in): create a service user, give it the instance role **IAM_ORG_MANAGER**, create a personal access token for it and set `auth.management_token`. Each new team then gets its own Zitadel organization with its creator as owner. Set `auth.management_url` only if TexInk reaches Zitadel's API at another address than the issuer.

Company sign-in: turn off Zitadel's own organization domain validation (TexInk verifies domains itself by DNS). A team's IT admin registers the redirect address shown on the team's Settings page (`<issuer>/idps/callback`) with their identity provider. `auth.dns_resolver_url` must be reachable over HTTPS (default Cloudflare DNS-over-HTTPS); add it to the outbound allowlist.

## Compile workers and TeX Live

Workers run the `texink-compiler` image (`images/compiler.Dockerfile`), built
on the TeX Live 2026 image (`images/texlive.Dockerfile`: full scheme, no
documentation or sources, shell escape off, `openin_any`/`openout_any` set to
`p` (writes stay in the project; the sandbox hides host files from reads), the tree owned by root and read-only, no setuid files). CI
(`.github/workflows/images.yml`) builds both, compiles the documents in
`tests/images/` with pdfLaTeX, LuaLaTeX and XeLaTeX inside the image, runs the
sandbox suite in it, and pushes `ghcr.io/<owner>/tex.ink/texlive:2026` and
`ghcr.io/<owner>/tex.ink/compiler:<commit>` / `:latest` from main. The same
workflow builds the server image, starts it against PostgreSQL, and pushes
`ghcr.io/<owner>/tex.ink/server`.

The worker runs as UID 10001 and needs, for its sandbox:

- gVisor: `runsc` on the host and the container started with access to it, or
- namespaces (bubblewrap): unprivileged user namespaces, e.g.
  `--security-opt seccomp=unconfined --security-opt apparmor=unconfined`
  with `kernel.unprivileged_userns_clone=1` on the host, and on Ubuntu 24.04
  or later `kernel.apparmor_restrict_unprivileged_userns=0` (otherwise
  bubblewrap fails with `loopback: Failed RTM_NEWADDR`).

Without either, the default `auto` setting falls back to the plain tier
(resource limits only), which is not safe for untrusted documents. Set `TEXINK_COMPILER_SANDBOX` to `gvisor` or
`namespaces` in production so a missing sandbox stops the worker instead of
degrading.

## TeX Live package catalog

Package search and the missing-package hints in the editor read a catalog of
TeX Live packages kept in PostgreSQL. Load it after the first migration and
again whenever the compiler image moves to a new TeX Live:

```sh
# From the CTAN mirror (the current release):
texink-cli packages import https://mirror.ctan.org/systems/texlive/tlnet/tlpkg/texlive.tlpdb.xz
# Or from the exact image the workers run:
docker run --rm --entrypoint cat ghcr.io/<owner>/tex.ink/texlive:2026 \
  /opt/texlive/2026/tlpkg/texlive.tlpdb > texlive.tlpdb
texink-cli packages import texlive.tlpdb
texink-cli packages status
```

The import replaces the catalog in one transaction and takes a few seconds.

## Email (SMTP)

Invitations are sent by email. In production set `mail.transport = "smtp"`,
`mail.smtp_url` (credentials go in the URL, for example
`smtps://user:password@smtp.example.org:465`) and `mail.from` to an address
your SMTP provider may send from (with SPF and DKIM for its domain). The
server refuses to start in production without them. Sending happens while
the owner waits, with `mail.timeout_secs`; a failure keeps the invitation and
tells the owner to press Resend.

## Support email (Resend inbound)

The Help button works without any of this; these settings add email.

1. In Resend, add a receiving domain (or use the `*.resend.app` address) and point its MX records as Resend says.
2. Add a webhook to `https://<app host>/api/v1/integrations/support/inbound` with the event `email.received`, and copy its signing secret.
3. Set `TEXINK_SUPPORT__ADDRESS` (for example `support@tex.ink`), `TEXINK_SUPPORT__INBOUND_SECRET` (the `whsec_...` secret), `TEXINK_SUPPORT__RESEND_API_KEY`, and optionally `TEXINK_SUPPORT__NOTIFY_EMAIL`.

Answers go out through the normal mail settings with Reply-To set to the support address and `[#number]` in the subject, so customer replies join the same conversation. Emails from addresses that match a verified account are linked to that account.

## Running the service: status page, maintenance, privacy

- The public status page is at `/status` on the app's address (`GET /api/v1/status`). The job `status.checks` checks every 5 minutes the database, the compile queue (a worker seen in the last 2 minutes, nothing waiting over 2 minutes), the sign-in service (`{issuer}/.well-known/openid-configuration`) and whether the AI provider is set up. A component shows degraded after 2 failed checks in a row. Incidents are written in the console under Status and maintenance; link the page from the landing site's footer if wanted.
- Maintenance mode (console, Status and maintenance) refuses every change with 503 for everyone but operators and shows a red banner. Turn it on before a risky migration, off after.
- Personal data exports are built by the job `privacy.exports` (every minute), stored for 7 days and announced by email (needs mail configured). Erasure requests received by email or letter are entered and carried out in the console under Privacy requests.
- Stripe Radar early fraud warnings need the two `radar.early_fraud_warning.*` events on the webhook endpoint.

## Customer emails and cancel offers (CRM)

Automatic emails (welcome, getting started, trial ending, payment failed, plan ended, win-back) and campaigns go out through the normal mail settings, so mail must work first. Edit the texts in the admin console under Automatic emails; turn them all off with `TEXINK_CRM__LIFECYCLE_EMAILS=false`.

Campaigns and the win-back email only reach people who turned on Product news (off by default) and verified their email. Every email carries a preferences link and a one-click `List-Unsubscribe` header.

When someone cancels, they pick a reason. People who say it costs too much get a discount if `TEXINK_CRM__RETENTION_COUPON` names a Stripe coupon id (describe it to them in `TEXINK_CRM__RETENTION_OFFER`, for example "Stay for 50% off your next 3 months"). People who don't use it enough, finished, or hit problems are offered a pause of `TEXINK_CRM__PAUSE_MONTHS` months (default 2, 0 turns it off). The reason is also sent to Stripe.

## GitHub App (Git sync)

GitHub sync runs through a GitHub App that you register once for the
installation (Settings, Developer settings, GitHub Apps, New GitHub App):

1. **Callback URL**: `<public_url>/api/v1/integrations/github/callback`. Turn on
   **Expire user authorization tokens** (TexInk refreshes them) and
   **Request user authorization (OAuth) during installation**.
2. **Setup URL**: the same callback URL, with **Redirect on update** on.
3. **Webhook URL**: `<public_url>/api/v1/integrations/github/webhook`, with a
   random **webhook secret**. Subscribe to the **Push** event.
4. **Repository permissions**: Contents read and write, Metadata read.
   No account permissions are needed.
5. Generate a **client secret**.

Then set `github.app_slug` (the `<slug>` in `github.com/apps/<slug>`),
`github.client_id`, `github.client_secret` and `github.webhook_secret`, and
make sure `security.encryption_key` is set: user tokens are stored encrypted
with it. Every repository call uses the signed-in person's own GitHub token,
so GitHub enforces their access to each repository and commits carry their
name. The server must be able to reach `github.com` and `api.github.com`.

### Zotero

Register an application at <https://www.zotero.org/oauth/apps> with the
callback URL `<public_url>/api/v1/integrations/zotero/callback`, then set
`zotero.client_key` and `zotero.client_secret`. TexInk asks people for
read-only access to their library and groups; the API key Zotero returns
is stored encrypted like GitHub tokens. The server must be able to reach
`www.zotero.org` and `api.zotero.org`.

### Printed copies (Lulu and Stripe)

Printing uses Lulu's Print API and Stripe. Create an API client at
<https://developers.lulu.com> (start with the sandbox at
<https://developers.sandbox.lulu.com> and `print.api_url =
"https://api.sandbox.lulu.com"`), add a payment method to the Lulu account
(Lulu charges it for each print job), and set `print.client_key` and
`print.client_secret`. In Lulu's developer portal subscribe a webhook for
`PRINT_JOB_STATUS_CHANGED` to `<public_url>/api/v1/integrations/lulu/webhook`.
Without the webhook the `print.poll` job still asks Lulu every 5 minutes.

In Stripe set `billing.stripe_secret_key`, then add a webhook endpoint
`<public_url>/api/v1/integrations/stripe/webhook` for
`checkout.session.completed`, `checkout.session.async_payment_succeeded` and
`checkout.session.expired`, and put its signing secret in
`billing.stripe_webhook_secret`. The same endpoint serves paid plans (see
below). Customers pay Lulu's price plus
`print.markup_percent` (20% by default). The print partner fetches the PDFs
from signed storage URLs, so storage must be reachable from the internet.

### Paid plans (Stripe subscriptions)

Paid plans use the same Stripe account and webhook endpoint as printing. Add
these events to the endpoint: `customer.subscription.created`,
`customer.subscription.updated`, `customer.subscription.deleted`,
`invoice.paid`, `invoice.payment_succeeded` and `invoice.payment_failed`.

Turn on the Customer Portal (Settings, Billing, Customer portal): allow
updating the payment method, viewing invoices and cancelling at the end of the
period. To let people switch plans there, create a product with a monthly and a
yearly price for each paid plan and list them in `billing.prices`, for example
`"pro:monthly" = "price_..."`; without it, Checkout uses inline prices from the
plans table and plan switches happen by cancelling and upgrading again.
`billing.grace_days` (7 by default) is how long a plan stays after a failed
payment. In Stripe's subscription settings, set failed payments to cancel the
subscription once retries are exhausted.

### Finance in the admin console

The admin console's Finance, Payments and customer Billing pages read a local
copy of Stripe (customers, subscriptions, invoices, payments, refunds,
disputes, payouts) kept by the same webhook endpoint. Add these events to it
as well, or simply choose "all events": `customer.created`,
`customer.updated`, `customer.deleted`, `customer.subscription.paused`,
`customer.subscription.resumed`, `invoice.created`, `invoice.finalized`,
`invoice.updated`, `invoice.voided`, `invoice.marked_uncollectible`,
`charge.succeeded`, `charge.failed`, `charge.refunded`, `charge.updated`,
`charge.captured`, `charge.refund.updated`, `refund.created`,
`refund.updated`, `refund.failed`, `charge.dispute.created`,
`charge.dispute.updated`, `charge.dispute.closed`, `radar.early_fraud_warning.created`, `radar.early_fraud_warning.updated`, `payout.created`,
`payout.updated`, `payout.paid` and `payout.failed` (the full list is
`EVENT_TYPES` in `crates/api/src/finance.rs`).

The first `finance.sync` job (every 15 minutes, or "Sync with Stripe" on the
Finance page) imports the whole Stripe history and rebuilds the MRR history
from it; later runs replay events from Stripe's events API (kept 30 days), so
a missed webhook is caught up. Fees come from each payment's balance
transaction. The secret key needs read access to these objects and write
access to subscriptions, invoices and refunds for the operator actions
(change plan, cancel, refund, retry a payment); every action is written to
the admin audit log with its reason.

## Landing site

`apps/landing` builds to static files in `apps/landing/build` (`pnpm --filter @texink/landing build`); serve them from any static host or CDN at the public domain, with `.html` files answered for paths without an extension (most hosts do this; with nginx use `try_files $uri $uri.html $uri/ =404`). Set these when building:

- `TEXINK_APP_URL`: the app's address, for "Sign in", "Start writing" and "Use this template" (default `https://app.tex.ink`).
- `TEXINK_SITE_URL`: the site's own address, for canonical links and the sitemap (default `https://tex.ink`).
- `TEXINK_API_URL`: optional; the pricing page reads `/api/v1/plans` from it at build time, so rebuild after changing prices. Without it the built-in plans are used.
- `TEXINK_CONTACT_EMAIL`: shown on the legal pages and in the footer (default `hello@tex.ink`).

Have the terms and privacy pages reviewed by a lawyer before launch.

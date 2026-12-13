# Deploying TexInk

This document grows with each work item. It lists every external service TexInk needs and how to configure it.

## Zitadel (identity)

TexInk uses a self-hosted Zitadel v4 instance as its identity provider.

1. Create a project named TexInk. Its project id is the token audience: set `auth.audiences = ["<project id>"]`.
2. In the project, create a role with key `admin`. Users granted this role can open the admin console, provided they signed in with a second factor.
3. Create a web application of type "User Agent" with authentication method PKCE, and redirect URIs for the web app and admin console.
4. In the application's token settings, choose **JWT** as the access token type and enable **User roles inside ID token / access token** and **User info inside access token**. TexInk reads `email`, `email_verified`, `name`, `picture`, `amr` and the `urn:zitadel:iam:org:project:roles` claim from the access token and never calls Zitadel per request.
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
sandbox suite in it, and pushes `ghcr.io/<owner>/texink-texlive:2026` and
`ghcr.io/<owner>/texink-compiler:<commit>` / `:latest` from main.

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
docker run --rm --entrypoint cat ghcr.io/<owner>/texink-texlive:2026 \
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

## Landing site

`apps/landing` builds to static files in `apps/landing/build` (`pnpm --filter @texink/landing build`); serve them from any static host or CDN at the public domain, with `.html` files answered for paths without an extension (most hosts do this; with nginx use `try_files $uri $uri.html $uri/ =404`). Set these when building:

- `TEXINK_APP_URL`: the app's address, for "Sign in", "Start writing" and "Use this template" (default `https://app.tex.ink`).
- `TEXINK_SITE_URL`: the site's own address, for canonical links and the sitemap (default `https://tex.ink`).
- `TEXINK_API_URL`: optional; the pricing page reads `/api/v1/plans` from it at build time, so rebuild after changing prices. Without it the built-in plans are used.
- `TEXINK_CONTACT_EMAIL`: shown on the legal pages and in the footer (default `hello@tex.ink`).

Have the terms and privacy pages reviewed by a lawyer before launch.

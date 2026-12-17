-- Finance for the admin back office: a local copy of the Stripe objects
-- behind revenue figures, kept by webhooks and a periodic sync (which also
-- imports the whole history once). Amounts are in the currency's smallest
-- unit (cents). Every table keys on Stripe's own id.

CREATE TABLE stripe_customers (
    id            text PRIMARY KEY,
    -- The TexInk workspace paying, when known.
    workspace_id  uuid REFERENCES workspaces (id) ON DELETE SET NULL,
    email         text,
    name          text,
    -- ISO country of the billing address, else of the card.
    country       text,
    delinquent    boolean NOT NULL DEFAULT false,
    deleted       boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL,
    synced_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_customers_workspace_idx ON stripe_customers (workspace_id);

CREATE TABLE stripe_subscriptions (
    id                    text PRIMARY KEY,
    customer_id           text NOT NULL,
    workspace_id          uuid REFERENCES workspaces (id) ON DELETE SET NULL,
    -- Stripe's status: active, trialing, past_due, canceled, …
    status                text NOT NULL,
    -- The TexInk plan, when the price maps to one.
    plan                  text,
    price_id              text,
    product_id            text,
    currency              text NOT NULL,
    -- day, week, month or year, with its count.
    interval              text NOT NULL,
    interval_count        integer NOT NULL DEFAULT 1,
    quantity              integer NOT NULL DEFAULT 1,
    -- Monthly value of the subscription after discounts, whatever its
    -- status.
    mrr                   bigint NOT NULL DEFAULT 0,
    -- What it adds to MRR now: `mrr` while active or past due, else 0.
    -- Each change of this value is an MRR movement.
    contribution          bigint NOT NULL DEFAULT 0,
    cancel_at_period_end  boolean NOT NULL DEFAULT false,
    current_period_end    timestamptz,
    trial_end             timestamptz,
    pause_collection      boolean NOT NULL DEFAULT false,
    started_at            timestamptz NOT NULL,
    canceled_at           timestamptz,
    ended_at              timestamptz,
    -- Why the customer left, from Stripe's cancellation details.
    cancellation_reason   text,
    cancellation_feedback text,
    created_at            timestamptz NOT NULL,
    synced_at             timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_subscriptions_customer_idx ON stripe_subscriptions (customer_id);
CREATE INDEX stripe_subscriptions_workspace_idx ON stripe_subscriptions (workspace_id);

-- Every change in MRR, classified per customer.
CREATE TABLE stripe_mrr_movements (
    id               bigserial PRIMARY KEY,
    subscription_id  text NOT NULL,
    customer_id      text NOT NULL,
    at               timestamptz NOT NULL,
    kind             text NOT NULL
        CHECK (kind IN ('new', 'expansion', 'contraction', 'churn', 'reactivation')),
    delta            bigint NOT NULL,
    currency         text NOT NULL,
    plan             text,
    created_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_mrr_movements_at_idx ON stripe_mrr_movements (at);
CREATE INDEX stripe_mrr_movements_customer_idx ON stripe_mrr_movements (customer_id, at);

CREATE TABLE stripe_invoices (
    id                    text PRIMARY KEY,
    customer_id           text NOT NULL,
    subscription_id       text,
    number                text,
    -- draft, open, paid, uncollectible, void
    status                text NOT NULL,
    billing_reason        text,
    currency              text NOT NULL,
    subtotal              bigint NOT NULL DEFAULT 0,
    tax                   bigint NOT NULL DEFAULT 0,
    total                 bigint NOT NULL DEFAULT 0,
    amount_due            bigint NOT NULL DEFAULT 0,
    amount_paid           bigint NOT NULL DEFAULT 0,
    amount_remaining      bigint NOT NULL DEFAULT 0,
    attempt_count         integer NOT NULL DEFAULT 0,
    next_payment_attempt  timestamptz,
    hosted_invoice_url    text,
    invoice_pdf           text,
    period_start          timestamptz,
    period_end            timestamptz,
    created_at            timestamptz NOT NULL,
    paid_at               timestamptz,
    -- First failed payment attempt, as seen by TexInk.
    first_failed_at       timestamptz,
    synced_at             timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_invoices_customer_idx ON stripe_invoices (customer_id, created_at DESC);
CREATE INDEX stripe_invoices_status_idx ON stripe_invoices (status, created_at DESC);

CREATE TABLE stripe_charges (
    id                   text PRIMARY KEY,
    customer_id          text,
    invoice_id           text,
    payment_intent_id    text,
    balance_transaction  text,
    amount               bigint NOT NULL,
    amount_refunded      bigint NOT NULL DEFAULT 0,
    currency             text NOT NULL,
    -- succeeded, pending, failed
    status               text NOT NULL,
    description          text,
    failure_code         text,
    failure_message      text,
    card_brand           text,
    card_last4           text,
    country              text,
    -- Stripe's fee and what reached the balance, once known.
    fee                  bigint,
    net                  bigint,
    disputed             boolean NOT NULL DEFAULT false,
    created_at           timestamptz NOT NULL,
    synced_at            timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_charges_customer_idx ON stripe_charges (customer_id, created_at DESC);
CREATE INDEX stripe_charges_created_idx ON stripe_charges (created_at);

CREATE TABLE stripe_refunds (
    id                 text PRIMARY KEY,
    charge_id          text,
    payment_intent_id  text,
    amount             bigint NOT NULL,
    currency           text NOT NULL,
    status             text NOT NULL,
    reason             text,
    created_at         timestamptz NOT NULL,
    synced_at          timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_refunds_charge_idx ON stripe_refunds (charge_id);
CREATE INDEX stripe_refunds_created_idx ON stripe_refunds (created_at);

CREATE TABLE stripe_disputes (
    id               text PRIMARY KEY,
    charge_id        text,
    amount           bigint NOT NULL,
    currency         text NOT NULL,
    -- needs_response, under_review, won, lost, warning_*
    status           text NOT NULL,
    reason           text,
    evidence_due_by  timestamptz,
    created_at       timestamptz NOT NULL,
    synced_at        timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_disputes_charge_idx ON stripe_disputes (charge_id);

CREATE TABLE stripe_payouts (
    id            text PRIMARY KEY,
    amount        bigint NOT NULL,
    currency      text NOT NULL,
    status        text NOT NULL,
    arrival_date  timestamptz,
    created_at    timestamptz NOT NULL,
    synced_at     timestamptz NOT NULL DEFAULT now()
);

-- One row: how far the sync has come.
CREATE TABLE stripe_sync_state (
    id                 boolean PRIMARY KEY DEFAULT true CHECK (id),
    -- The whole history was imported at this moment.
    backfilled_at      timestamptz,
    -- Events up to this Stripe `created` time are processed.
    events_until       bigint NOT NULL DEFAULT 0,
    last_run_at        timestamptz,
    last_error         text,
    -- A pass holds this lease while it runs.
    running_until      timestamptz
);
INSERT INTO stripe_sync_state (id) VALUES (true);

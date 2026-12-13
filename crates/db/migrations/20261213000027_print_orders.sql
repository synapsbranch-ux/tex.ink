-- Printed copies (P1): orders paid through Stripe and printed and shipped
-- by Lulu. Files are kept as blobs so the order prints what was ordered.

CREATE TYPE print_order_status AS ENUM (
    'pending_payment', -- Stripe Checkout is open
    'paid',            -- paid, not yet accepted by the printer
    'submitted',       -- with the printer, waiting for production
    'in_production',
    'shipped',
    'canceled',        -- never paid, or canceled before production
    'refunded',        -- paid, then refunded (canceled or refused by the printer)
    'failed'           -- needs attention: could not reach the printer
);

CREATE TABLE print_orders (
    id                  uuid PRIMARY KEY,
    user_id             uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    project_id          uuid REFERENCES projects (id) ON DELETE SET NULL,
    title               text NOT NULL,
    -- What was chosen (product, size, ink, paper, finish, cover design).
    options             jsonb NOT NULL,
    pod_package_id      text NOT NULL,
    page_count          integer NOT NULL CHECK (page_count > 0),
    quantity            integer NOT NULL CHECK (quantity BETWEEN 1 AND 50),
    shipping_level      text NOT NULL,
    address             jsonb NOT NULL,
    currency            text NOT NULL,
    -- Lulu's price and what the customer pays, in cents.
    cost_cents          bigint NOT NULL,
    price_cents         bigint NOT NULL,
    interior_sha256     text NOT NULL,
    cover_sha256        text NOT NULL,
    status              print_order_status NOT NULL DEFAULT 'pending_payment',
    stripe_session_id   text,
    payment_intent      text,
    lulu_job_id         bigint,
    lulu_status         text,
    status_message      text,
    tracking_urls       text[] NOT NULL DEFAULT '{}',
    carrier             text,
    arrival_min         text,
    arrival_max         text,
    paid_at             timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX print_orders_user ON print_orders (user_id, created_at DESC);
CREATE UNIQUE INDEX print_orders_session ON print_orders (stripe_session_id);
CREATE UNIQUE INDEX print_orders_lulu ON print_orders (lulu_job_id);
CREATE INDEX print_orders_open ON print_orders (status, updated_at)
    WHERE status IN ('paid', 'submitted', 'in_production', 'pending_payment');

-- Ordered files stay while an order references them.
ALTER TABLE notifications DROP CONSTRAINT IF EXISTS notifications_kind_check;
ALTER TABLE notifications ADD CONSTRAINT notifications_kind_check CHECK (kind IN
    ('invitation', 'mention', 'assigned', 'suggestion', 'transfer', 'role', 'billing', 'print'));
ALTER TABLE notification_prefs DROP CONSTRAINT IF EXISTS notification_prefs_kind_check;
ALTER TABLE notification_prefs ADD CONSTRAINT notification_prefs_kind_check CHECK (kind IN
    ('invitation', 'mention', 'assigned', 'suggestion', 'transfer', 'role', 'billing', 'print'));

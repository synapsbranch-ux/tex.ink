-- Back office phase 4: feature flags, installation settings (maintenance,
-- sign-up blocking), abuse (blocked domains, Stripe fraud warnings),
-- privacy requests (GDPR export and deletion) and the public status page.

CREATE TABLE feature_flags (
    key          text PRIMARY KEY CHECK (key ~ '^[a-z][a-z0-9_.-]{1,62}$'),
    description  text NOT NULL DEFAULT '',
    -- On for everyone.
    everyone     boolean NOT NULL DEFAULT false,
    -- On for this share of accounts, picked by a stable hash of the user id.
    percent      smallint NOT NULL DEFAULT 0 CHECK (percent BETWEEN 0 AND 100),
    -- On for accounts on these plans.
    plans        text[] NOT NULL DEFAULT '{}',
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);

-- Per-account exceptions: forced on or off, whatever the rules above say.
CREATE TABLE feature_flag_users (
    key         text NOT NULL REFERENCES feature_flags (key) ON DELETE CASCADE ON UPDATE CASCADE,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    enabled     boolean NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (key, user_id)
);
CREATE INDEX feature_flag_users_user ON feature_flag_users (user_id);

-- Installation-wide switches, such as maintenance mode.
CREATE TABLE app_settings (
    key         text PRIMARY KEY,
    value       jsonb NOT NULL,
    updated_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Email domains whose sign-ups are refused (on top of the built-in list of
-- throwaway-address services, when blocking is on).
CREATE TABLE blocked_email_domains (
    domain      text PRIMARY KEY CHECK (domain ~ '^[a-z0-9.-]+\.[a-z]{2,}$'),
    reason      text NOT NULL DEFAULT '',
    created_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- Stripe Radar early fraud warnings (radar.early_fraud_warning.*).
CREATE TABLE stripe_fraud_warnings (
    id           text PRIMARY KEY,
    charge_id    text,
    fraud_type   text NOT NULL DEFAULT '',
    actionable   boolean NOT NULL DEFAULT true,
    customer_id  text,
    amount       bigint,
    currency     text,
    created_at   timestamptz NOT NULL DEFAULT now()
);

-- Data protection requests: a copy of someone's data, or erasing it. The
-- law gives a month to answer; due_at keeps the deadline.
CREATE TABLE privacy_requests (
    id            uuid PRIMARY KEY,
    user_id       uuid REFERENCES users (id) ON DELETE SET NULL,
    email         text NOT NULL,
    kind          text NOT NULL CHECK (kind IN ('export', 'deletion')),
    status        text NOT NULL DEFAULT 'open'
                  CHECK (status IN ('open', 'processing', 'done', 'failed', 'canceled')),
    -- Who asked: the person in the app, or an operator for them.
    source        text NOT NULL CHECK (source IN ('user', 'admin')),
    note          text NOT NULL DEFAULT '',
    created_by    uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    due_at        timestamptz NOT NULL DEFAULT now() + interval '30 days',
    completed_at  timestamptz,
    -- For exports: the archive and until when it can be downloaded.
    blob_sha256   text,
    size_bytes    bigint,
    expires_at    timestamptz,
    error         text
);
CREATE INDEX privacy_requests_status ON privacy_requests (status, due_at);
CREATE INDEX privacy_requests_user ON privacy_requests (user_id, created_at DESC);

-- Incidents and maintenance shown on the public status page.
CREATE TABLE status_incidents (
    id          uuid PRIMARY KEY,
    title       text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    impact      text NOT NULL CHECK (impact IN ('minor', 'major', 'maintenance')),
    status      text NOT NULL
                CHECK (status IN ('investigating', 'identified', 'monitoring', 'resolved')),
    components  text[] NOT NULL DEFAULT '{}',
    created_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz
);
CREATE INDEX status_incidents_created ON status_incidents (created_at DESC);

CREATE TABLE status_updates (
    id           uuid PRIMARY KEY,
    incident_id  uuid NOT NULL REFERENCES status_incidents (id) ON DELETE CASCADE,
    status       text NOT NULL,
    message      text NOT NULL CHECK (char_length(message) BETWEEN 1 AND 4000),
    created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX status_updates_incident ON status_updates (incident_id, created_at);

-- Automatic checks of each part of the service, counted per day.
CREATE TABLE status_checks (
    component  text NOT NULL,
    day        date NOT NULL,
    total      integer NOT NULL DEFAULT 0,
    ok         integer NOT NULL DEFAULT 0,
    last_ok    boolean NOT NULL DEFAULT true,
    last_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (component, day)
);

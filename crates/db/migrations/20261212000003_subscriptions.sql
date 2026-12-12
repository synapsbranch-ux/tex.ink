-- Subscriptions (written by the billing module from Stripe webhooks) and
-- manual plan grants (written from the admin console and the v1 import).
-- Both attach to a workspace: a user's personal workspace or a team.

CREATE TYPE subscription_status AS ENUM (
    'incomplete', 'trialing', 'active', 'past_due', 'canceled', 'unpaid'
);
CREATE TYPE billing_period AS ENUM ('monthly', 'annual');

CREATE TABLE subscriptions (
    id                      uuid PRIMARY KEY,
    workspace_id            uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    plan                    text NOT NULL REFERENCES plan_limits (plan),
    status                  subscription_status NOT NULL,
    period                  billing_period NOT NULL,
    seats                   integer NOT NULL DEFAULT 1 CHECK (seats >= 1),
    stripe_customer_id      text NOT NULL,
    stripe_subscription_id  text NOT NULL UNIQUE,
    current_period_end      timestamptz NOT NULL,
    cancel_at_period_end    boolean NOT NULL DEFAULT false,
    -- After a failed payment, rights hold until this moment.
    grace_until             timestamptz,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX subscriptions_workspace_idx ON subscriptions (workspace_id);

CREATE TABLE plan_grants (
    id            uuid PRIMARY KEY,
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    plan          text NOT NULL REFERENCES plan_limits (plan),
    seats         integer NOT NULL DEFAULT 1 CHECK (seats >= 1),
    reason        text NOT NULL,
    granted_by    uuid REFERENCES users (id) ON DELETE SET NULL,
    starts_at     timestamptz NOT NULL DEFAULT now(),
    ends_at       timestamptz,
    revoked_at    timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX plan_grants_workspace_idx ON plan_grants (workspace_id);

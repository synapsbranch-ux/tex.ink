-- Lifetime deals: one-time purchases (or admin grants) that give a
-- workspace a plan for the life of the product. Tiers stack on the same
-- workspace: seats and storage add up, the highest tier sets the features,
-- and seats are capped at 10 per workspace.

-- Plans the licences resolve to. `custom` keeps them off the monthly
-- pricing list; prices only rank them against subscriptions.
INSERT INTO plan_limits (
    plan, display_name, custom, per_seat, price_monthly_cents, price_annual_monthly_cents,
    max_projects, compile_timeout_secs, concurrent_compiles, compile_weight,
    collaborators_per_project, history_days, storage_bytes, storage_bytes_per_seat,
    ai_credits_monthly, images_monthly, personal_access_tokens,
    mcp_write, github_sync, zotero, team_features
) VALUES
    ('lifetime_solo', 'Lifetime Solo', true, false, 3000, 3000,
     NULL, 240, 2, 2, NULL, NULL, 5::bigint * 1024 * 1024 * 1024, 0,
     1000, 50, 10, true, true, true, false),
    ('lifetime_duo', 'Lifetime Duo', true, true, 3000, 3000,
     NULL, 240, 2, 2, NULL, NULL, 15::bigint * 1024 * 1024 * 1024, 0,
     1000, 50, 10, true, true, true, true),
    ('lifetime_team', 'Lifetime Team', true, true, 3500, 3500,
     NULL, 600, 3, 3, NULL, NULL, 50::bigint * 1024 * 1024 * 1024, 0,
     1000, 50, 20, true, true, true, true)
ON CONFLICT (plan) DO NOTHING;

CREATE TABLE lifetime_licenses (
    id                     uuid PRIMARY KEY,
    workspace_id           uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    -- Who paid (or who the admin granted it to).
    buyer_id               uuid REFERENCES users (id) ON DELETE SET NULL,
    tier                   text NOT NULL CHECK (tier IN ('solo', 'duo', 'team')),
    source                 text NOT NULL CHECK (source IN ('stripe', 'admin')),
    -- pending: Checkout open; active; upgraded: replaced by a higher tier;
    -- refunded; revoked (by an admin); expired: Checkout not paid.
    status                 text NOT NULL CHECK (status IN
                               ('pending', 'active', 'upgraded', 'refunded', 'revoked', 'expired')),
    -- What this licence cost the buyer, after the credit of an upgrade.
    amount_cents           integer NOT NULL DEFAULT 0 CHECK (amount_cents >= 0),
    -- What the replaced licence had paid, when this is an upgrade.
    credit_cents           integer NOT NULL DEFAULT 0 CHECK (credit_cents >= 0),
    refunded_cents         integer NOT NULL DEFAULT 0 CHECK (refunded_cents >= 0),
    currency               text NOT NULL DEFAULT 'usd',
    upgraded_from          uuid REFERENCES lifetime_licenses (id) ON DELETE SET NULL,
    stripe_session_id      text UNIQUE,
    stripe_payment_intent  text,
    note                   text,
    granted_by             uuid REFERENCES users (id) ON DELETE SET NULL,
    activated_at           timestamptz,
    ended_at               timestamptz,
    end_reason             text,
    created_at             timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX lifetime_licenses_workspace_idx ON lifetime_licenses (workspace_id);
CREATE INDEX lifetime_licenses_buyer_idx ON lifetime_licenses (buyer_id);
CREATE INDEX lifetime_licenses_intent_idx ON lifetime_licenses (stripe_payment_intent);

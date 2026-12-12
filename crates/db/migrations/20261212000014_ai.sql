-- AI: switches, the credit balance of each workspace and a record of every
-- model call. One credit is 0.01 USD of provider cost; amounts are kept in
-- millicredits (0.00001 USD) so small calls are counted exactly.

ALTER TABLE user_preferences ADD COLUMN ai_enabled boolean NOT NULL DEFAULT true;
-- A team admin turns AI off for the whole team.
ALTER TABLE workspaces ADD COLUMN ai_enabled boolean NOT NULL DEFAULT true;

CREATE TABLE ai_credit_balances (
    workspace_id        uuid PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    -- Start of the month (UTC) the monthly allowance below belongs to.
    period_start        timestamptz NOT NULL,
    -- Part of this month's plan allowance already spent.
    used_millicredits   bigint NOT NULL DEFAULT 0 CHECK (used_millicredits >= 0),
    -- Bonus credits granted by admins; they carry over and are spent after
    -- the monthly allowance. The last call before running out may take
    -- this below zero.
    bonus_millicredits  bigint NOT NULL DEFAULT 0,
    updated_at          timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE ai_usage (
    id                  uuid PRIMARY KEY,
    workspace_id        uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    user_id             uuid REFERENCES users (id) ON DELETE SET NULL,
    project_id          uuid REFERENCES projects (id) ON DELETE SET NULL,
    -- What the call was for, such as `quick:rephrase` or `agent`.
    operation           text NOT NULL,
    model               text NOT NULL,
    prompt_tokens       integer NOT NULL DEFAULT 0,
    completion_tokens   integer NOT NULL DEFAULT 0,
    cost_micro_usd      bigint NOT NULL CHECK (cost_micro_usd >= 0),
    millicredits        bigint NOT NULL CHECK (millicredits >= 0),
    created_at          timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ai_usage_workspace_idx ON ai_usage (workspace_id, created_at);
CREATE INDEX ai_usage_user_idx ON ai_usage (user_id, created_at);

-- Admin grants of bonus credits, for the audit trail.
CREATE TABLE ai_credit_grants (
    id                  uuid PRIMARY KEY,
    workspace_id        uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    granted_by          uuid REFERENCES users (id) ON DELETE SET NULL,
    millicredits        bigint NOT NULL,
    reason              text NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ai_credit_grants_workspace_idx ON ai_credit_grants (workspace_id, created_at);

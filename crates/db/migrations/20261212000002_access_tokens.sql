-- Personal access tokens for MCP and API clients. Only a SHA-256 hash of
-- the token is stored; the token is shown once at creation.

CREATE TYPE token_scope AS ENUM ('read', 'write');

CREATE TABLE personal_access_tokens (
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    scope         token_scope NOT NULL,
    -- First characters of the token, shown in lists to tell tokens apart.
    prefix        text NOT NULL,
    token_hash    bytea NOT NULL UNIQUE,
    expires_at    timestamptz,
    last_used_at  timestamptz,
    revoked_at    timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX personal_access_tokens_user_idx ON personal_access_tokens (user_id);

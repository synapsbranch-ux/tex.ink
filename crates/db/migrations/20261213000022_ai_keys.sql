-- Bring your own AI key: a member's own OpenRouter key, encrypted by the
-- server (the database never sees it in clear). AI calls made with it are
-- recorded for the member's history but never debit credits.
CREATE TABLE user_ai_keys (
    user_id             uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    provider            text NOT NULL CHECK (provider IN ('openrouter')),
    key_ciphertext      bytea NOT NULL,
    -- The last characters, to tell keys apart: `…3f9a`.
    key_hint            text NOT NULL,
    -- Off keeps the key but goes back to the workspace's credits.
    enabled             boolean NOT NULL DEFAULT true,
    verified_at         timestamptz,
    -- Why the provider last refused the key, until it works again.
    last_error          text,
    last_used_at        timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE ai_usage ADD COLUMN own_key boolean NOT NULL DEFAULT false;

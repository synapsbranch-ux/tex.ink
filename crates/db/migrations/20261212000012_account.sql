-- Editor and account preferences, one row per user, and tombstones of
-- deleted accounts.

CREATE TABLE user_preferences (
    user_id         uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    font_family     text NOT NULL DEFAULT 'monospace'
                    CHECK (font_family IN ('monospace', 'jetbrains-mono', 'fira-code', 'source-code-pro', 'ibm-plex-mono')),
    font_size       smallint NOT NULL DEFAULT 14 CHECK (font_size BETWEEN 10 AND 28),
    line_height     real NOT NULL DEFAULT 1.5 CHECK (line_height BETWEEN 1.0 AND 2.5),
    appearance      text NOT NULL DEFAULT 'system' CHECK (appearance IN ('system', 'light', 'dark')),
    syntax_theme    text NOT NULL DEFAULT 'default'
                    CHECK (syntax_theme IN ('default', 'solarized', 'one', 'github', 'dracula')),
    keymap          text NOT NULL DEFAULT 'default' CHECK (keymap IN ('default', 'vim', 'emacs')),
    line_wrapping   boolean NOT NULL DEFAULT true,
    spellcheck      boolean NOT NULL DEFAULT true,
    default_mode    text NOT NULL DEFAULT 'code' CHECK (default_mode IN ('code', 'visual')),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

-- A deleted account's row is removed. Its identity subject is kept here only
-- as a SHA-256 hash, so access tokens issued before the deletion cannot
-- silently create a new account; tokens issued after it can.
CREATE TABLE account_tombstones (
    subject_sha256  bytea PRIMARY KEY,
    deleted_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX account_tombstones_deleted_idx ON account_tombstones (deleted_at);

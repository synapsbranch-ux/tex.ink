-- GitHub sync (I4): a person's GitHub authorization, projects linked to a
-- repository branch with the tree they last synced, commits TexInk pushed,
-- and webhook deliveries already processed.

-- One GitHub authorization per person. Tokens are encrypted by the server
-- (AES-256-GCM, key from configuration) and bound to the user id.
CREATE TABLE github_accounts (
    user_id             uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    github_id           bigint NOT NULL,
    login               text NOT NULL,
    name                text,
    access_token        bytea NOT NULL,
    access_expires_at   timestamptz,
    refresh_token       bytea,
    refresh_expires_at  timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX github_accounts_github_id ON github_accounts (github_id);

-- Pending sign-ins. Only a hash of the state value is kept; it is used once.
CREATE TABLE github_oauth_states (
    state_hash  text PRIMARY KEY,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    return_to   text NOT NULL,
    expires_at  timestamptz NOT NULL
);

CREATE TYPE github_link_state AS ENUM ('ok', 'unavailable');

CREATE TABLE github_links (
    project_id      uuid PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    installation_id bigint NOT NULL,
    repo_id         bigint NOT NULL,
    owner           text NOT NULL,
    repo            text NOT NULL,
    branch          text NOT NULL,
    -- The commit the project was last synced with (pull or push); NULL
    -- until the first sync.
    base_commit     text,
    -- The branch moved on GitHub since the last sync.
    behind          boolean NOT NULL DEFAULT false,
    remote_head     text,
    state           github_link_state NOT NULL DEFAULT 'ok',
    linked_by       uuid REFERENCES users (id) ON DELETE SET NULL,
    synced_at       timestamptz,
    -- A pull or push holds the link until this time.
    sync_lease      timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX github_links_repo ON github_links (repo_id, branch);
CREATE INDEX github_links_installation ON github_links (installation_id);

-- The Git blob of each path at base_commit: the common ancestor of the
-- three-way comparison between the project, the base and the branch.
CREATE TABLE github_base_files (
    project_id  uuid NOT NULL REFERENCES github_links (project_id) ON DELETE CASCADE,
    path        text NOT NULL,
    git_sha     text NOT NULL,
    mode        text NOT NULL,
    PRIMARY KEY (project_id, path)
);

-- Commits TexInk pushed, so their webhooks do not mark the project behind.
CREATE TABLE github_pushed_commits (
    project_id  uuid NOT NULL REFERENCES github_links (project_id) ON DELETE CASCADE,
    sha         text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, sha)
);

-- Git blob ids of stored files, so a push does not reread unchanged blobs.
CREATE TABLE git_blob_ids (
    sha256  text PRIMARY KEY,
    git_sha text NOT NULL
);

-- Webhook deliveries already processed, by provider and delivery id.
CREATE TABLE webhook_deliveries (
    provider    text NOT NULL,
    delivery_id text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, delivery_id)
);

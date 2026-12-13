-- Zotero (I5): a person's Zotero key, projects linked to a library or a
-- collection synced into a .bib file, and the citation keys handed out.

-- One Zotero key per person, encrypted by the server and bound to the user.
CREATE TABLE zotero_accounts (
    user_id         uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    zotero_user_id  bigint NOT NULL,
    username        text NOT NULL,
    api_key         bytea NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

-- Pending OAuth exchanges, by a hash of the temporary token. The token
-- secret is kept encrypted. Each is used once.
CREATE TABLE zotero_oauth_states (
    token_hash    text PRIMARY KEY,
    user_id       uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_secret  bytea NOT NULL,
    return_to     text NOT NULL,
    expires_at    timestamptz NOT NULL
);

CREATE TABLE zotero_links (
    project_id       uuid PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    -- Whose Zotero key the project reads with.
    linked_by        uuid REFERENCES users (id) ON DELETE SET NULL,
    library_kind     text NOT NULL CHECK (library_kind IN ('user', 'group')),
    library_id       bigint NOT NULL,
    library_name     text NOT NULL,
    collection_key   text,
    collection_name  text,
    path             text NOT NULL,
    -- Zotero's library version at the last sync (for If-Modified-Since-Version).
    library_version  bigint,
    item_count       integer NOT NULL DEFAULT 0,
    synced_at        timestamptz,
    next_sync_at     timestamptz NOT NULL DEFAULT now(),
    failures         integer NOT NULL DEFAULT 0,
    last_error       text,
    -- 'unavailable' when the key that reads it is gone; relinking fixes it.
    state            text NOT NULL DEFAULT 'ok' CHECK (state IN ('ok', 'unavailable')),
    sync_lease       timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX zotero_links_due ON zotero_links (next_sync_at) WHERE state = 'ok';
CREATE INDEX zotero_links_linked_by ON zotero_links (linked_by);

-- Citation keys are handed out once per item and project and never change.
-- `cited` items were added from the citation search and stay in the .bib
-- even when outside the linked collection.
CREATE TABLE zotero_citekeys (
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    item_key    text NOT NULL,
    citekey     text NOT NULL,
    cited       boolean NOT NULL DEFAULT false,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, item_key),
    UNIQUE (project_id, citekey)
);

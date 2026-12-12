-- Each project's text is one yrs document. Its state is a compacted
-- snapshot plus an append-only log of updates since the snapshot.
-- Every text document is a shared text named `doc:<entry id>`.

DROP TABLE doc_states;

CREATE TABLE collab_snapshots (
    project_id      uuid PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    state           bytea NOT NULL,
    -- Highest update id merged into `state`.
    last_update_id  bigint NOT NULL DEFAULT 0,
    updated_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE collab_updates (
    id          bigserial PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    data        bytea NOT NULL,
    -- Replica that produced the update, so it can skip its own echoes.
    origin      text NOT NULL DEFAULT '',
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX collab_updates_project_idx ON collab_updates (project_id, id);

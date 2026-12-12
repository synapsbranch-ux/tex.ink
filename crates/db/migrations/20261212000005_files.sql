-- Project file trees, document state, blobs and uploads.

-- Every binary stored once under its SHA-256. `refcount` counts the
-- references (project files, versions, compile inputs) so the sweeper can
-- delete orphans.
CREATE TABLE blobs (
    sha256           text PRIMARY KEY CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    size             bigint NOT NULL CHECK (size >= 0),
    refcount         integer NOT NULL DEFAULT 0 CHECK (refcount >= 0),
    -- When refcount last dropped to zero; the sweeper deletes after a delay.
    orphaned_at      timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX blobs_orphaned_idx ON blobs (orphaned_at) WHERE refcount = 0;

CREATE TYPE entry_kind AS ENUM ('folder', 'doc', 'file');

CREATE TABLE project_entries (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    parent_id   uuid REFERENCES project_entries (id) ON DELETE CASCADE,
    kind        entry_kind NOT NULL,
    name        text NOT NULL CHECK (octet_length(name) BETWEEN 1 AND 255),
    blob_sha256 text REFERENCES blobs (sha256),
    -- Bytes: the blob size for files, the UTF-8 text size for documents.
    size        bigint NOT NULL DEFAULT 0,
    created_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CHECK ((kind = 'file') = (blob_sha256 IS NOT NULL))
);
CREATE UNIQUE INDEX project_entries_name_idx
    ON project_entries (project_id, COALESCE(parent_id, '00000000-0000-0000-0000-000000000000'::uuid), name);
CREATE INDEX project_entries_project_idx ON project_entries (project_id);
CREATE INDEX project_entries_blob_idx ON project_entries (blob_sha256) WHERE blob_sha256 IS NOT NULL;

ALTER TABLE projects
    ADD CONSTRAINT projects_main_document_fk
    FOREIGN KEY (main_document_id) REFERENCES project_entries (id) ON DELETE SET NULL;

-- Text documents as yrs state. The collaboration service appends updates
-- and compacts them into this snapshot.
CREATE TABLE doc_states (
    doc_id      uuid PRIMARY KEY REFERENCES project_entries (id) ON DELETE CASCADE,
    state       bytea NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Uploads waiting for the browser to send the bytes. Unconfirmed uploads
-- expire after a day.
CREATE TABLE uploads (
    id          uuid PRIMARY KEY,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    parent_id   uuid REFERENCES project_entries (id) ON DELETE CASCADE,
    name        text NOT NULL,
    sha256      text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    size        bigint NOT NULL CHECK (size >= 0),
    replace     boolean NOT NULL DEFAULT false,
    expires_at  timestamptz NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX uploads_expiry_idx ON uploads (expires_at);

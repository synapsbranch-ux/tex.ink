-- Project history (R4): versions, their files, who edited since the last
-- version, and the activity feed.

-- Document text in versions, stored once per content.
CREATE TABLE history_texts (
    sha256      text PRIMARY KEY CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    body        text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TYPE version_kind AS ENUM ('auto', 'label', 'restore', 'pull', 'import');

CREATE TABLE project_versions (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    number      integer NOT NULL CHECK (number > 0),
    kind        version_kind NOT NULL,
    label       text CHECK (label IS NULL OR char_length(label) BETWEEN 1 AND 200),
    -- People who edited since the previous version.
    authors     uuid[] NOT NULL DEFAULT '{}',
    created_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    -- Hash of the file list and contents, to skip versions without changes.
    digest      text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, number)
);
CREATE INDEX project_versions_project_idx ON project_versions (project_id, number DESC);

-- The files of a version. Documents point at their text, files at their
-- blob (counted in `blobs.refcount`).
CREATE TABLE version_entries (
    version_id   uuid NOT NULL REFERENCES project_versions (id) ON DELETE CASCADE,
    path         text NOT NULL CHECK (octet_length(path) BETWEEN 1 AND 4096),
    entry_id     uuid NOT NULL,
    kind         entry_kind NOT NULL,
    text_sha256  text REFERENCES history_texts (sha256),
    blob_sha256  text REFERENCES blobs (sha256),
    size         bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (version_id, path),
    CHECK ((kind = 'doc') = (text_sha256 IS NOT NULL)),
    CHECK ((kind = 'file') = (blob_sha256 IS NOT NULL))
);

-- Who edited a project since its last version, and when.
CREATE TABLE history_pending (
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    first_at    timestamptz NOT NULL DEFAULT now(),
    last_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, user_id)
);

-- The activity feed.
CREATE TABLE project_events (
    id          bigserial PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    user_id     uuid REFERENCES users (id) ON DELETE SET NULL,
    kind        text NOT NULL CHECK (char_length(kind) BETWEEN 1 AND 64),
    data        jsonb NOT NULL DEFAULT '{}',
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX project_events_project_idx ON project_events (project_id, id DESC);

-- A deleted row that held a blob gives its reference back, whether the
-- row goes alone or with its project. Explicit releases in the file code
-- are replaced by this trigger.
CREATE FUNCTION release_blob_reference() RETURNS trigger AS $$
BEGIN
    IF OLD.blob_sha256 IS NOT NULL THEN
        UPDATE blobs
           SET refcount = refcount - 1,
               orphaned_at = CASE WHEN refcount = 1 THEN now() ELSE orphaned_at END
         WHERE sha256 = OLD.blob_sha256 AND refcount > 0;
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER project_entries_release_blob
    AFTER DELETE ON project_entries
    FOR EACH ROW EXECUTE FUNCTION release_blob_reference();

CREATE TRIGGER version_entries_release_blob
    AFTER DELETE ON version_entries
    FOR EACH ROW EXECUTE FUNCTION release_blob_reference();

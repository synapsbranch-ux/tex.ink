-- Review comments (R1): threads anchored to a range of a document, with replies.
CREATE TABLE comment_threads (
    id             uuid PRIMARY KEY,
    project_id     uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- Deleting a document deletes its comments.
    file_id        uuid NOT NULL REFERENCES project_entries (id) ON DELETE CASCADE,
    -- Base64 Yjs relative positions, so the range follows the text.
    anchor_start   text NOT NULL CHECK (octet_length(anchor_start) BETWEEN 1 AND 512),
    anchor_end     text NOT NULL CHECK (octet_length(anchor_end) BETWEEN 1 AND 512),
    -- The commented text when the thread started, shown if the text is gone.
    quote          text NOT NULL CHECK (char_length(quote) <= 1000),
    -- Set when the thread discusses a suggestion.
    suggestion_id  uuid,
    author_id      uuid REFERENCES users (id) ON DELETE SET NULL,
    assignee_id    uuid REFERENCES users (id) ON DELETE SET NULL,
    resolved_at    timestamptz,
    resolved_by    uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX comment_threads_project_idx ON comment_threads (project_id, created_at);
CREATE INDEX comment_threads_assignee_idx ON comment_threads (assignee_id) WHERE assignee_id IS NOT NULL;

CREATE TABLE comments (
    id          uuid PRIMARY KEY,
    thread_id   uuid NOT NULL REFERENCES comment_threads (id) ON DELETE CASCADE,
    author_id   uuid REFERENCES users (id) ON DELETE SET NULL,
    body        text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 10000),
    -- Members mentioned with @, for notifications.
    mentions    uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(mentions) <= 20),
    created_at  timestamptz NOT NULL DEFAULT now(),
    edited_at   timestamptz
);
CREATE INDEX comments_thread_idx ON comments (thread_id, created_at);
CREATE INDEX comments_mentions_idx ON comments USING gin (mentions);

-- Project chat (R3): one conversation per project, with mentions and
-- per-member read markers for unread counters.
CREATE TABLE chat_messages (
    id          uuid PRIMARY KEY,
    -- Order and read markers; ids are not ordered across servers.
    seq         bigserial NOT NULL UNIQUE,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    author_id   uuid REFERENCES users (id) ON DELETE SET NULL,
    body        text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 4000),
    mentions    uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(mentions) <= 20),
    created_at  timestamptz NOT NULL DEFAULT now(),
    edited_at   timestamptz
);
CREATE INDEX chat_messages_project_idx ON chat_messages (project_id, seq);
CREATE INDEX chat_messages_mentions_idx ON chat_messages USING gin (mentions);

-- The newest message each member has seen.
CREATE TABLE chat_reads (
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    last_seq    bigint NOT NULL DEFAULT 0,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, user_id)
);

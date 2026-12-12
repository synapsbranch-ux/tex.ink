-- The AI assistant: conversations with the agent, and trial compiles the
-- agent runs on its own working copy of a project.

CREATE TABLE ai_conversations (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- Conversations are private to the member who had them.
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title       text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ai_conversations_owner ON ai_conversations (project_id, user_id, updated_at DESC);

CREATE TABLE ai_messages (
    id               uuid PRIMARY KEY,
    conversation_id  uuid NOT NULL REFERENCES ai_conversations (id) ON DELETE CASCADE,
    role             text NOT NULL CHECK (role IN ('user', 'assistant')),
    content          text NOT NULL,
    -- For answers: what the agent did on the way (tool calls, compiles,
    -- suggestions made), shown under the answer.
    steps            jsonb NOT NULL DEFAULT '[]',
    created_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ai_messages_conversation ON ai_messages (conversation_id, created_at);

-- A trial compile builds the agent's working copy. It never replaces, and
-- is never replaced by, the members' own compiles, and is not the
-- project's latest compile.
ALTER TABLE compiles ADD COLUMN trial boolean NOT NULL DEFAULT false;

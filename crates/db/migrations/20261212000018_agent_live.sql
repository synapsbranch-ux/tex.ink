-- Agent mode writes into the live document; its turn can be undone once.
ALTER TABLE ai_messages
    -- [{"file_id", "path", "before", "after"}] for the documents the turn changed.
    ADD COLUMN changes jsonb,
    ADD COLUMN undone_at timestamptz;

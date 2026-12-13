-- Each member's choice of AI models; NULL means the server's default.
CREATE TABLE user_ai_models (
    user_id      uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- The assistant, the agent and figure code.
    agent_model  text CHECK (char_length(agent_model) BETWEEN 3 AND 120),
    -- Quick edits from the AI menu.
    quick_model  text CHECK (char_length(quick_model) BETWEEN 3 AND 120),
    -- Generated images.
    image_model  text CHECK (char_length(image_model) BETWEEN 3 AND 120),
    updated_at   timestamptz NOT NULL DEFAULT now()
);

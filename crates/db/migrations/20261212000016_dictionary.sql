-- Words a user added to their personal spellcheck dictionary.
CREATE TABLE user_dictionary_words (
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    word        text NOT NULL CHECK (char_length(word) BETWEEN 1 AND 64),
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, word)
);

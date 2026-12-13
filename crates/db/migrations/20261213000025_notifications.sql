-- Notifications (N1): what happened that concerns one member, shown in the
-- in-app center and, when the member wants it, batched into an email.
CREATE TABLE notifications (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind         text NOT NULL
                 CHECK (kind IN ('invitation', 'mention', 'assigned', 'suggestion', 'transfer', 'role', 'billing')),
    project_id   uuid REFERENCES projects (id) ON DELETE CASCADE,
    actor_id     uuid REFERENCES users (id) ON DELETE SET NULL,
    title        text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 300),
    body         text NOT NULL DEFAULT '' CHECK (char_length(body) <= 1000),
    -- A path in the web app, such as /project/<id>?panel=chat.
    url          text NOT NULL DEFAULT '' CHECK (char_length(url) <= 500 AND (url = '' OR url LIKE '/%')),
    -- Shown in the in-app center (the member's preference when created).
    in_app       boolean NOT NULL DEFAULT true,
    -- none: no email; pending: waits for the next digest; sent or skipped.
    email_state  text NOT NULL DEFAULT 'none' CHECK (email_state IN ('none', 'pending', 'sent', 'skipped')),
    created_at   timestamptz NOT NULL DEFAULT now(),
    read_at      timestamptz
);
CREATE INDEX notifications_user_idx ON notifications (user_id, created_at DESC) WHERE in_app;
CREATE INDEX notifications_unread_idx ON notifications (user_id) WHERE in_app AND read_at IS NULL;
CREATE INDEX notifications_email_idx ON notifications (created_at) WHERE email_state = 'pending';

-- Per-member choices; a missing row means the kind's defaults.
CREATE TABLE notification_prefs (
    user_id  uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind     text NOT NULL,
    in_app   boolean NOT NULL,
    email    boolean NOT NULL,
    PRIMARY KEY (user_id, kind)
);

-- Messages from the operators shown at the top of every open session.
CREATE TABLE system_banners (
    id          uuid PRIMARY KEY,
    message     text NOT NULL CHECK (char_length(message) BETWEEN 1 AND 500),
    level       text NOT NULL DEFAULT 'info' CHECK (level IN ('info', 'warning', 'critical')),
    link_url    text CHECK (link_url IS NULL OR link_url ~ '^(https://|/)'),
    starts_at   timestamptz NOT NULL DEFAULT now(),
    ends_at     timestamptz,
    created_by  text NOT NULL DEFAULT 'operator',
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX system_banners_live_idx ON system_banners (starts_at, ends_at);

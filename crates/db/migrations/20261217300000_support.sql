-- Customer support: conversations from the app's Help button and from email,
-- internal notes on customers, and read-only "view as" sessions.

CREATE TABLE support_tickets (
    id               uuid PRIMARY KEY,
    -- A short number people can quote ("#42"), also in email subjects.
    number           bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    -- The customer, when known. Email-only conversations have none.
    user_id          uuid REFERENCES users (id) ON DELETE SET NULL,
    email            text NOT NULL,
    name             text,
    subject          text NOT NULL,
    -- open: waiting on us; pending: waiting on the customer; closed.
    status           text NOT NULL DEFAULT 'open'
                     CHECK (status IN ('open', 'pending', 'closed')),
    priority         text NOT NULL DEFAULT 'normal'
                     CHECK (priority IN ('low', 'normal', 'high', 'urgent')),
    channel          text NOT NULL CHECK (channel IN ('app', 'email')),
    assignee_id      uuid REFERENCES users (id) ON DELETE SET NULL,
    -- Where the customer was when they asked (page, project, browser).
    context          jsonb NOT NULL DEFAULT '{}',
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    last_customer_at timestamptz NOT NULL DEFAULT now(),
    last_admin_at    timestamptz,
    closed_at        timestamptz,
    -- The customer has not read our last answer in the app.
    customer_unread  boolean NOT NULL DEFAULT false
);

CREATE INDEX support_tickets_status ON support_tickets (status, last_customer_at);
CREATE INDEX support_tickets_user ON support_tickets (user_id, updated_at DESC);
CREATE INDEX support_tickets_email ON support_tickets (lower(email));

CREATE TABLE support_messages (
    id               uuid PRIMARY KEY,
    ticket_id        uuid NOT NULL REFERENCES support_tickets (id) ON DELETE CASCADE,
    -- customer: from the customer; admin: our answer; internal: a note
    -- only operators see.
    kind             text NOT NULL CHECK (kind IN ('customer', 'admin', 'internal')),
    author_id        uuid REFERENCES users (id) ON DELETE SET NULL,
    body             text NOT NULL,
    -- Inbound emails, so a webhook delivered twice adds one message.
    email_id         text UNIQUE,
    created_at       timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX support_messages_ticket ON support_messages (ticket_id, created_at);

-- Notes operators keep on a customer: a person or a team.
CREATE TABLE customer_notes (
    id               uuid PRIMARY KEY,
    user_id          uuid REFERENCES users (id) ON DELETE CASCADE,
    workspace_id     uuid REFERENCES workspaces (id) ON DELETE CASCADE,
    author_id        uuid REFERENCES users (id) ON DELETE SET NULL,
    body             text NOT NULL,
    pinned           boolean NOT NULL DEFAULT false,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    CHECK (num_nonnulls(user_id, workspace_id) = 1)
);

CREATE INDEX customer_notes_user ON customer_notes (user_id, created_at DESC);
CREATE INDEX customer_notes_workspace ON customer_notes (workspace_id, created_at DESC);

-- An operator seeing the app as a customer sees it, read-only, for a while.
CREATE TABLE admin_view_sessions (
    id               uuid PRIMARY KEY,
    admin_id         uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    user_id          uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash       bytea NOT NULL UNIQUE,
    reason           text NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    expires_at       timestamptz NOT NULL,
    ended_at         timestamptz
);

CREATE INDEX admin_view_sessions_user ON admin_view_sessions (user_id, created_at DESC);

ALTER TABLE notifications DROP CONSTRAINT IF EXISTS notifications_kind_check;
ALTER TABLE notifications ADD CONSTRAINT notifications_kind_check CHECK (kind IN
    ('invitation', 'mention', 'assigned', 'suggestion', 'transfer', 'role', 'billing', 'print', 'support'));
ALTER TABLE notification_prefs DROP CONSTRAINT IF EXISTS notification_prefs_kind_check;
ALTER TABLE notification_prefs ADD CONSTRAINT notification_prefs_kind_check CHECK (kind IN
    ('invitation', 'mention', 'assigned', 'suggestion', 'transfer', 'role', 'billing', 'print', 'support'));

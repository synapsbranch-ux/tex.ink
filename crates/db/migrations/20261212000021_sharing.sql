-- Sharing (S1): email invitations, share links (read, edit, public view)
-- and the sharing audit trail.

-- A pending invitation. Only a hash of the emailed token is kept; resending
-- replaces it, so an older email stops working. Accepting deletes the row.
CREATE TABLE project_invitations (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    email       text NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    role        project_role NOT NULL CHECK (role <> 'owner'),
    token_hash  bytea NOT NULL UNIQUE,
    invited_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    sent_at     timestamptz NOT NULL DEFAULT now(),
    expires_at  timestamptz NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX project_invitations_email_idx ON project_invitations (project_id, lower(email));
CREATE INDEX project_invitations_recipient_idx ON project_invitations (lower(email));

-- One link per kind that the owner turns on, regenerates or turns off.
-- `read` and `edit` join the project as a viewer or an editor; `public`
-- shows a read-only page to anyone, without an account. The token is
-- kept as is so the owner can copy the link again.
CREATE TABLE project_share_links (
    project_id  uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    kind        text NOT NULL CHECK (kind IN ('read', 'edit', 'public')),
    token       text NOT NULL UNIQUE CHECK (length(token) >= 32),
    created_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, kind)
);

-- Every sharing action. Kept with the project; team admins export it.
CREATE TABLE sharing_events (
    id              uuid PRIMARY KEY,
    project_id      uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    actor_id        uuid REFERENCES users (id) ON DELETE SET NULL,
    action          text NOT NULL,
    subject_user_id uuid REFERENCES users (id) ON DELETE SET NULL,
    subject_email   text,
    role            project_role,
    detail          text,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX sharing_events_project_idx ON sharing_events (project_id, created_at DESC);

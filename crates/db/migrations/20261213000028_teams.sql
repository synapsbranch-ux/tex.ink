-- Teams (S2): team-wide project access, team templates, team invitations,
-- the team AI switch and member activity.

-- What every team member may do with a team project by default. NULL keeps
-- the project to the people it is shared with.
ALTER TABLE projects
    ADD COLUMN team_access project_role CHECK (team_access <> 'owner'),
    ADD COLUMN team_template boolean NOT NULL DEFAULT false;

-- Rows that exist only because of `projects.team_access`. They follow the
-- team's members and the setting; a direct share replaces them.
ALTER TABLE project_members ADD COLUMN via_team boolean NOT NULL DEFAULT false;

ALTER TABLE users ADD COLUMN last_seen_at timestamptz;

-- A pending invitation to a team. Only a hash of the emailed token is kept.
CREATE TABLE team_invitations (
    id            uuid PRIMARY KEY,
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    email         text NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    role          workspace_role NOT NULL,
    token_hash    bytea NOT NULL UNIQUE,
    invited_by    uuid REFERENCES users (id) ON DELETE SET NULL,
    sent_at       timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX team_invitations_email_idx ON team_invitations (workspace_id, lower(email));
CREATE INDEX team_invitations_recipient_idx ON team_invitations (lower(email));

-- Team changes that are not about one project (members, roles, settings).
CREATE TABLE team_events (
    id              uuid PRIMARY KEY,
    workspace_id    uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    actor_id        uuid REFERENCES users (id) ON DELETE SET NULL,
    action          text NOT NULL,
    subject_user_id uuid REFERENCES users (id) ON DELETE SET NULL,
    subject_email   text,
    detail          text,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX team_events_workspace_idx ON team_events (workspace_id, created_at DESC);

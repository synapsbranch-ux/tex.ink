-- Archive and trash are per member, so each collaborator organises their
-- own dashboard. Deleting permanently is the owner's action on a project
-- they have trashed; other members leave instead.

ALTER TABLE projects DROP COLUMN archived_at, DROP COLUMN trashed_at;

ALTER TABLE project_members
    ADD COLUMN archived_at timestamptz,
    ADD COLUMN trashed_at  timestamptz;

-- Members of a team workspace. Personal workspaces have no rows: their
-- owner is `workspaces.owner_id`.
CREATE TYPE workspace_role AS ENUM ('admin', 'member');

CREATE TABLE workspace_members (
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    user_id       uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role          workspace_role NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id)
);
CREATE INDEX workspace_members_user_idx ON workspace_members (user_id);

CREATE INDEX projects_name_trgm_idx ON projects (lower(name));

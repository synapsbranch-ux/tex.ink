-- One server owns a live document at a time. Others relay their sockets to
-- `address`. A lease that is not renewed expires and can be taken over.
CREATE TABLE collab_leases (
    project_id  uuid PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    owner       text NOT NULL,
    address     text NOT NULL,
    expires_at  timestamptz NOT NULL
);

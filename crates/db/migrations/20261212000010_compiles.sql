-- The compile queue and compile history. A table read with
-- FOR UPDATE SKIP LOCKED replaces a message broker.

CREATE TYPE compile_state AS ENUM (
    'queued', 'running', 'succeeded', 'failed', 'timed_out', 'stopped', 'errored', 'replaced'
);

CREATE TABLE compiles (
    id              uuid PRIMARY KEY,
    project_id      uuid NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- Account charged for the compile: the project's workspace.
    workspace_id    uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    requested_by    uuid REFERENCES users (id) ON DELETE SET NULL,
    state           compile_state NOT NULL DEFAULT 'queued',
    auto            boolean NOT NULL DEFAULT false,
    clean           boolean NOT NULL DEFAULT false,
    engine          text NOT NULL,
    main_file       text NOT NULL,
    timeout_secs    integer NOT NULL,
    weight          integer NOT NULL DEFAULT 1,
    max_running     integer NOT NULL DEFAULT 1,
    -- [{path, hash, size}] captured when the compile was requested.
    manifest        jsonb NOT NULL,
    attempts        integer NOT NULL DEFAULT 0,
    worker_name     text,
    -- Server holding the worker's connection, so a stop reaches it.
    server_origin   text,
    queued_at       timestamptz NOT NULL DEFAULT now(),
    started_at      timestamptz,
    finished_at     timestamptz,
    duration_ms     bigint,
    pages           integer,
    -- Sizes of produced outputs: {pdf, synctex, log, blg}.
    produced        jsonb,
    -- Parsed problems from the logs.
    entries         jsonb,
    detail          text,
    outputs_deleted boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX compiles_one_waiting ON compiles (project_id) WHERE state = 'queued';
CREATE UNIQUE INDEX compiles_one_running ON compiles (project_id) WHERE state = 'running';
CREATE INDEX compiles_queue ON compiles (queued_at) WHERE state = 'queued';
CREATE INDEX compiles_running ON compiles (workspace_id) WHERE state = 'running';
CREATE INDEX compiles_project ON compiles (project_id, queued_at DESC);
CREATE INDEX compiles_expiry ON compiles (finished_at) WHERE NOT outputs_deleted;

-- The worker that last built each project, for warm caches.
CREATE TABLE compile_affinity (
    project_id  uuid PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    worker_name text NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

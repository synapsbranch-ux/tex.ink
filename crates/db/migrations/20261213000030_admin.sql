-- Admin console (D1): the admin audit log, connected compile workers,
-- daily activity and daily platform snapshots for the statistics charts.

-- Every action taken from the admin console.
CREATE TABLE admin_audit (
    id            uuid PRIMARY KEY,
    actor_id      uuid REFERENCES users (id) ON DELETE SET NULL,
    -- Kept so the log still names the actor after the account is gone.
    actor_email   text NOT NULL,
    -- Such as `user.ban`, `plan.update`, `banner.publish`.
    action        text NOT NULL,
    -- `user`, `workspace`, `project`, `plan` or `banner`.
    target_kind   text NOT NULL,
    target_id     text NOT NULL,
    -- A readable name for the target at the time: an email, a plan name.
    target_label  text NOT NULL DEFAULT '',
    detail        jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX admin_audit_created_idx ON admin_audit (created_at DESC);
CREATE INDEX admin_audit_action_idx ON admin_audit (action, created_at DESC);
CREATE INDEX admin_audit_target_idx ON admin_audit (target_kind, target_id);

-- Compile workers connected to any server, so every replica's console sees
-- all of them. Each server writes its own rows: on connect, on load changes
-- and on a heartbeat; rows not seen for a while are stale.
CREATE TABLE compile_workers (
    id              uuid PRIMARY KEY,
    name            text NOT NULL,
    server_origin   text NOT NULL,
    tier            text NOT NULL,
    slots           integer NOT NULL,
    running         integer NOT NULL DEFAULT 0,
    draining        boolean NOT NULL DEFAULT false,
    connected_at    timestamptz NOT NULL DEFAULT now(),
    last_seen_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX compile_workers_server_idx ON compile_workers (server_origin);

-- Days on which a user used the app, for active-user counts.
CREATE TABLE user_activity_days (
    user_id  uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    day      date NOT NULL,
    PRIMARY KEY (day, user_id)
);

-- Figures that cannot be rebuilt from history later (stored bytes), taken
-- by a scheduled job and kept per day.
CREATE TABLE platform_snapshots (
    day            date PRIMARY KEY,
    users          bigint NOT NULL,
    projects       bigint NOT NULL,
    storage_bytes  bigint NOT NULL,
    taken_at       timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX users_created_idx ON users (created_at);
CREATE INDEX projects_created_idx ON projects (created_at);
CREATE INDEX compiles_queued_idx ON compiles (queued_at);
CREATE INDEX ai_usage_created_idx ON ai_usage (created_at);

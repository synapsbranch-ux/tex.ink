-- Institutions (S3): verified email domains with a join policy, requests
-- to join, and the team's own identity provider (kept in Zitadel; TexInk
-- stores what it shows, never the client secret).

CREATE TABLE team_domains (
    id            uuid PRIMARY KEY,
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    domain        text NOT NULL CHECK (domain = lower(domain) AND length(domain) BETWEEN 3 AND 253),
    -- Value of the TXT record that proves control of the domain.
    token         text NOT NULL,
    -- `invite`: people on the domain may join at once; `request`: they ask
    -- and an admin approves; `off`: nothing is suggested.
    policy        text NOT NULL DEFAULT 'request' CHECK (policy IN ('invite', 'request', 'off')),
    verified_at   timestamptz,
    created_by    uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id, domain)
);
-- A domain belongs to one team once verified.
CREATE UNIQUE INDEX team_domains_verified_idx ON team_domains (domain) WHERE verified_at IS NOT NULL;

CREATE TABLE team_join_requests (
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    user_id       uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id)
);

-- Suggestions a person dismissed, so they are not shown again.
CREATE TABLE team_suggestion_dismissals (
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    user_id       uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id)
);

CREATE TABLE team_identity_providers (
    workspace_id    uuid PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    kind            text NOT NULL CHECK (kind IN ('oidc', 'saml')),
    name            text NOT NULL,
    issuer          text,
    client_id       text,
    metadata_url    text,
    zitadel_idp_id  text NOT NULL,
    created_by      uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now()
);

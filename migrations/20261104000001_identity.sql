-- Identity module: organizations, InLights accounts, per-project roles, console sessions,
-- one-time links (invites, password resets) and an account activity log.
-- CHECK constraints mirror crates/identity/src/validate.rs.

CREATE SCHEMA IF NOT EXISTS identity;

CREATE TABLE identity.orgs (
    id          uuid PRIMARY KEY,
    slug        text NOT NULL CONSTRAINT orgs_slug_key UNIQUE
                CHECK (slug ~ '^[a-z][a-z0-9-]{0,30}[a-z0-9]$'),
    name        text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- InLights staff belong here.
INSERT INTO identity.orgs (id, slug, name)
VALUES ('01930000-0000-7000-8000-000000000001', 'inlights', 'InLights');

CREATE TABLE identity.users (
    id               uuid PRIMARY KEY,
    -- Stored lowercased; the app normalises before every lookup.
    email            text NOT NULL CONSTRAINT users_email_key UNIQUE
                     CHECK (email = lower(email) AND position('@' IN email) > 1),
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    org_id           uuid CONSTRAINT users_org_id_fkey
                     REFERENCES identity.orgs (id) ON DELETE RESTRICT,
    -- Platform operators (InLights staff) can use the Floor console.
    operator         boolean NOT NULL DEFAULT false,
    status           text NOT NULL DEFAULT 'active'
                     CHECK (status IN ('invited', 'active', 'disabled')),
    -- PHC string ($argon2id$...). Null until an invite link is used.
    password_hash    text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    last_sign_in_at  timestamptz
);

CREATE INDEX users_org_id_idx ON identity.users (org_id);

-- Each project declares its own roles (sac: admin/guard/user, stc: operator/admin/warden, …).
CREATE TABLE identity.project_roles (
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    role         text NOT NULL CHECK (role ~ '^[a-z][a-z0-9_-]{0,31}$'),
    description  text NOT NULL DEFAULT '' CHECK (char_length(description) <= 300),
    PRIMARY KEY (project_id, role)
);

-- At most one role per user per project.
CREATE TABLE identity.user_roles (
    user_id     uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    project_id  uuid NOT NULL,
    role        text NOT NULL,
    granted_by  text NOT NULL,
    granted_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, project_id),
    CONSTRAINT user_roles_role_fkey FOREIGN KEY (project_id, role)
        REFERENCES identity.project_roles (project_id, role) ON DELETE CASCADE
);

-- Console sessions. Only a SHA-256 of the bearer token is stored.
CREATE TABLE identity.sessions (
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    token_hash    bytea NOT NULL CONSTRAINT sessions_token_hash_key UNIQUE,
    user_agent    text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_seen_at  timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL
);

CREATE INDEX sessions_user_id_idx ON identity.sessions (user_id);

-- One-time links: invites and password resets. Only a SHA-256 of the token is stored.
CREATE TABLE identity.links (
    id          uuid PRIMARY KEY,
    user_id     uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    kind        text NOT NULL CHECK (kind IN ('invite', 'reset')),
    token_hash  bytea NOT NULL CONSTRAINT links_token_hash_key UNIQUE,
    created_by  text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    expires_at  timestamptz NOT NULL,
    used_at     timestamptz
);

CREATE INDEX links_user_id_idx ON identity.links (user_id);

CREATE TABLE identity.user_events (
    id       bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id  uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    at       timestamptz NOT NULL DEFAULT now(),
    kind     text NOT NULL,
    detail   text NOT NULL DEFAULT '',
    actor    text NOT NULL
);

CREATE INDEX user_events_user_at_idx ON identity.user_events (user_id, at DESC);

-- Core module: projects (tenants), their hostnames, and encrypted secrets.
-- Every Floor module owns one Postgres schema; this one is `core`.
-- CHECK constraints mirror crates/core/src/validate.rs.

CREATE SCHEMA IF NOT EXISTS core;

CREATE TABLE core.projects (
    id          uuid PRIMARY KEY,
    slug        text NOT NULL CONSTRAINT projects_slug_key UNIQUE
                CHECK (slug ~ '^[a-z][a-z0-9-]{0,30}[a-z0-9]$'),
    name        text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- One row per hostname so a hostname can only ever route to one project (the gateway's
-- routing table).
CREATE TABLE core.project_hostnames (
    hostname    text PRIMARY KEY CHECK (hostname = lower(hostname)),
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE
);

CREATE INDEX project_hostnames_project_id_idx ON core.project_hostnames (project_id);

-- Values are sealed with XChaCha20-Poly1305 under the floord master key (`key_id` names
-- which key); ciphertext = 24-byte nonce || AEAD output.
CREATE TABLE core.secrets (
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (name ~ '^[A-Z][A-Z0-9_]{0,63}$'),
    key_id      smallint NOT NULL,
    ciphertext  bytea NOT NULL,
    version     integer NOT NULL DEFAULT 1,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, name)
);

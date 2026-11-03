-- Data module (Phase 2a): a Postgres database and role per project, and a Valkey user per
-- project. Passwords are sealed under the master key (AAD: project id + "data:database" or
-- "data:cache") so operators and the project's service clients can fetch them.

CREATE SCHEMA IF NOT EXISTS data;

-- RESTRICT: a project can't be deleted while it still has a database (drop it first).
CREATE TABLE data.databases (
    project_id           uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE RESTRICT,
    name                 text NOT NULL CONSTRAINT databases_name_key UNIQUE,
    role_name            text NOT NULL CONSTRAINT databases_role_name_key UNIQUE,
    extensions           text[] NOT NULL DEFAULT '{}',
    connection_limit     integer NOT NULL CHECK (connection_limit BETWEEN 1 AND 500),
    key_id               smallint NOT NULL,
    password             bytea NOT NULL,
    created_at           timestamptz NOT NULL DEFAULT now(),
    created_by           text NOT NULL,
    password_rotated_at  timestamptz
);

CREATE TABLE data.caches (
    project_id           uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE RESTRICT,
    username             text NOT NULL CONSTRAINT caches_username_key UNIQUE,
    key_id               smallint NOT NULL,
    password             bytea NOT NULL,
    created_at           timestamptz NOT NULL DEFAULT now(),
    created_by           text NOT NULL,
    password_rotated_at  timestamptz
);

-- Project roles live on the same server; keep them out of Floor's own database.
DO $$
BEGIN
    EXECUTE format('REVOKE CONNECT, TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
END
$$;

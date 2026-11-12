-- Data module (Phase 3c): ingest rules that turn MQTT messages into rows in a project's own
-- database (a TimescaleDB hypertable when the extension is installed there).

CREATE TABLE data.ingest_rules (
    project_id      uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name            text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    topic           text NOT NULL CHECK (char_length(topic) <= 200),
    table_name      text NOT NULL CHECK (table_name ~ '^[a-z_][a-z0-9_]{0,62}$'),
    columns         jsonb NOT NULL,
    time_field      text CHECK (char_length(time_field) <= 100),
    retention_days  integer CHECK (retention_days BETWEEN 1 AND 36500),
    enabled         boolean NOT NULL DEFAULT true,
    rows            bigint NOT NULL DEFAULT 0,
    last_row_at     timestamptz,
    rejected        bigint NOT NULL DEFAULT 0,
    last_error      text CHECK (char_length(last_error) <= 2000),
    last_error_at   timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    created_by      text NOT NULL,
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, name)
);

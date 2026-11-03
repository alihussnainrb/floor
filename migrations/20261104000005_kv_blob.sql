-- Data module (Phase 2b): durable KV per project, and lifecycle rules for each project's
-- prefix in blob storage (the objects themselves live in the S3 bucket).

-- A project's KV goes with it when the project is deleted.
CREATE TABLE data.kv_entries (
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    key           text NOT NULL CHECK (octet_length(key) BETWEEN 1 AND 512),
    value         bytea NOT NULL,
    content_type  text NOT NULL DEFAULT 'application/octet-stream'
                  CHECK (char_length(content_type) <= 200),
    expires_at    timestamptz,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, key)
);

CREATE INDEX kv_entries_expires_at_idx ON data.kv_entries (expires_at)
    WHERE expires_at IS NOT NULL;

-- Objects under <project>/<prefix> older than delete_after_days are deleted hourly.
CREATE TABLE data.blob_rules (
    project_id         uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    prefix             text NOT NULL CHECK (octet_length(prefix) <= 200),
    delete_after_days  integer NOT NULL CHECK (delete_after_days BETWEEN 1 AND 3650),
    created_at         timestamptz NOT NULL DEFAULT now(),
    created_by         text NOT NULL,
    PRIMARY KEY (project_id, prefix)
);

-- Single uploads signed (and multipart uploads finished) since the last usage scan, which the
-- project's blob quota counts until a scan sees the object. In Postgres rather than floord's
-- memory, so a restart doesn't forget URLs that are still valid.
CREATE TABLE data.blob_reservations (
    id         bigserial PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    size       bigint NOT NULL CHECK (size >= 0),
    -- When the signed URL stops working (a finished upload: when it finished).
    expires_at timestamptz NOT NULL
);

CREATE INDEX blob_reservations_project ON data.blob_reservations (project_id);

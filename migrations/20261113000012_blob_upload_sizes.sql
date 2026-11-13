-- Resumable (multipart) uploads in progress, with the size each declared: every part's URL is
-- signed for exactly its length, and the project's blob quota counts them until they finish.
CREATE TABLE data.blob_uploads (
    upload_id  text PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    key        text NOT NULL,
    size       bigint NOT NULL CHECK (size > 0),
    part_size  bigint NOT NULL CHECK (part_size > 0),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX blob_uploads_project ON data.blob_uploads (project_id, created_at);

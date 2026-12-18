-- The console's SQL editor (Data > SQL editor): each project's saved queries, and every run
-- (who, what, how it ended) for the editor's history, kept 30 days. The audit log also gets
-- one line per run and per commit.

CREATE TABLE data.saved_queries (
    id         uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    sql        text NOT NULL CHECK (char_length(sql) <= 100000),
    created_by text NOT NULL,
    updated_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, name)
);

CREATE TABLE data.sql_runs (
    id         bigserial PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    actor      text NOT NULL,
    sql        text NOT NULL,
    mode       text NOT NULL CHECK (mode IN ('read', 'write', 'explain')),
    outcome    text NOT NULL CHECK (outcome IN ('ok', 'error', 'pending', 'committed', 'rolled_back', 'expired')),
    rows       bigint NOT NULL DEFAULT 0,
    ms         integer NOT NULL DEFAULT 0,
    error      text,
    -- A write's commit or rollback updates its run.
    pending_id uuid,
    at         timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX sql_runs_project_at_idx ON data.sql_runs (project_id, at DESC);
CREATE INDEX sql_runs_pending_idx ON data.sql_runs (pending_id) WHERE pending_id IS NOT NULL;

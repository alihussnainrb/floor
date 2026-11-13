-- Runtime: projects' workers (WebAssembly components), their deployed versions, each run, and
-- what they logged. Gateway routes can send a hostname or path to a worker.
CREATE SCHEMA runtime;

CREATE TABLE runtime.workers (
    id             uuid PRIMARY KEY,
    project_id     uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name           text NOT NULL CHECK (name ~ '^[a-z][a-z0-9-]{0,62}$'),
    memory_mb      integer NOT NULL DEFAULT 128 CHECK (memory_mb BETWEEN 8 AND 4096),
    timeout_secs   integer NOT NULL DEFAULT 30 CHECK (timeout_secs BETWEEN 1 AND 3600),
    concurrency    integer NOT NULL DEFAULT 16 CHECK (concurrency BETWEEN 1 AND 1000),
    vars           jsonb NOT NULL DEFAULT '{}',
    -- Take jobs from this queue of the project (cron schedules reach workers through queues).
    queue          text,
    enabled        boolean NOT NULL DEFAULT true,
    active_version integer,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, name)
);

-- The component itself is kept here (a Rust worker is a few hundred KB); the last 20 per worker.
CREATE TABLE runtime.versions (
    worker_id   uuid NOT NULL REFERENCES runtime.workers (id) ON DELETE CASCADE,
    number      integer NOT NULL,
    wasm        bytea NOT NULL,
    sha256      text NOT NULL,
    size_bytes  bigint NOT NULL,
    -- `http`, `jobs`.
    exports     text[] NOT NULL,
    message     text NOT NULL DEFAULT '',
    deployed_by text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (worker_id, number)
);

-- Kept 7 days.
CREATE TABLE runtime.invocations (
    id          uuid PRIMARY KEY,
    worker_id   uuid NOT NULL REFERENCES runtime.workers (id) ON DELETE CASCADE,
    version     integer NOT NULL,
    trigger     text NOT NULL CHECK (trigger IN ('http', 'invoke', 'job')),
    outcome     text NOT NULL CHECK (outcome IN ('ok', 'error', 'timeout', 'memory', 'busy')),
    status      integer,
    duration_ms bigint NOT NULL,
    error       text,
    detail      text NOT NULL DEFAULT '',
    started_at  timestamptz NOT NULL
);
CREATE INDEX invocations_worker_idx ON runtime.invocations (worker_id, started_at DESC);
CREATE INDEX invocations_started_idx ON runtime.invocations (started_at);

-- Kept 7 days.
CREATE TABLE runtime.logs (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    worker_id     uuid NOT NULL REFERENCES runtime.workers (id) ON DELETE CASCADE,
    invocation_id uuid NOT NULL,
    at            timestamptz NOT NULL,
    level         text NOT NULL,
    message       text NOT NULL
);
CREATE INDEX logs_worker_idx ON runtime.logs (worker_id, id DESC);
CREATE INDEX logs_invocation_idx ON runtime.logs (invocation_id);
CREATE INDEX logs_at_idx ON runtime.logs (at);

ALTER TABLE gateway.routes ADD COLUMN worker text;
ALTER TABLE gateway.routes DROP CONSTRAINT routes_kind_check;
ALTER TABLE gateway.routes ADD CONSTRAINT routes_kind_check
    CHECK (kind IN ('upstream', 'floor', 'media', 'mqtt', 'redirect', 'worker'));

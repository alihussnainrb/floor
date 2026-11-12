-- Jobs module (Phase 2c): per-project job queues (claimed with FOR UPDATE SKIP LOCKED and a
-- lease), cron schedules that enqueue into them, and a log of Floor's own background tasks.

CREATE SCHEMA IF NOT EXISTS jobs;

CREATE TABLE jobs.jobs (
    id            uuid PRIMARY KEY,
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    queue         text NOT NULL CHECK (queue ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    state         text NOT NULL CHECK (state IN ('waiting', 'running', 'done', 'failed')),
    payload       jsonb NOT NULL,
    attempts      integer NOT NULL DEFAULT 0,
    max_attempts  integer NOT NULL CHECK (max_attempts BETWEEN 1 AND 50),
    run_at        timestamptz NOT NULL DEFAULT now(),
    lease_token   uuid,
    lease_until   timestamptz,
    last_error    text CHECK (char_length(last_error) <= 2000),
    dedupe_key    text CHECK (char_length(dedupe_key) <= 200),
    source        text NOT NULL DEFAULT 'api',
    created_at    timestamptz NOT NULL DEFAULT now(),
    started_at    timestamptz,
    finished_at   timestamptz
);

-- Claiming: the oldest ready job of a queue.
CREATE INDEX jobs_ready_idx ON jobs.jobs (project_id, queue, run_at) WHERE state = 'waiting';
-- Expired leases go back to the queue.
CREATE INDEX jobs_lease_idx ON jobs.jobs (lease_until) WHERE state = 'running';
-- Retention of finished jobs, and the "done in 24 h" counts.
CREATE INDEX jobs_finished_idx ON jobs.jobs (project_id, queue, finished_at)
    WHERE state IN ('done', 'failed');
-- One live job per dedupe key.
CREATE UNIQUE INDEX jobs_dedupe_idx ON jobs.jobs (project_id, queue, dedupe_key)
    WHERE dedupe_key IS NOT NULL AND state IN ('waiting', 'running');

CREATE TABLE jobs.cron (
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    schedule      text NOT NULL CHECK (char_length(schedule) <= 100),
    timezone      text NOT NULL,
    queue         text NOT NULL CHECK (queue ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    payload       jsonb NOT NULL DEFAULT '{}'::jsonb,
    enabled       boolean NOT NULL DEFAULT true,
    next_run_at   timestamptz,
    last_run_at   timestamptz,
    last_job_id   uuid,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, name)
);

CREATE INDEX cron_due_idx ON jobs.cron (next_run_at) WHERE enabled;

CREATE TABLE jobs.platform_tasks (
    name              text PRIMARY KEY,
    every             text NOT NULL,
    last_started_at   timestamptz,
    last_finished_at  timestamptz,
    last_duration_ms  bigint,
    ok                boolean,
    note              text
);

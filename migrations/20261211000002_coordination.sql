-- Coordination for product backends: locks with fencing tokens (`cx.lock`) and sliding-window
-- rate limits (`cx.rate_limit`). Both are per project and go with it.

-- One holder per lock name. `holder` is the engine connection that took it
-- (`engine:<floord boot>:<connection>`), so a backend that dies loses its locks at once
-- instead of at the TTL. `token` only ever grows: a fencing token a device or a table can
-- compare, so a holder that lost its lock (paused, partitioned) can't act on a stale one.
CREATE SEQUENCE data.lock_tokens;

CREATE TABLE data.locks (
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name         text NOT NULL CHECK (octet_length(name) BETWEEN 1 AND 512),
    holder       text NOT NULL,
    token        bigint NOT NULL,
    expires_at   timestamptz NOT NULL,
    acquired_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, name)
);

CREATE INDEX locks_holder_idx ON data.locks (holder);
CREATE INDEX locks_expires_at_idx ON data.locks (expires_at);

-- Hits per key per fixed window; a decision weighs the previous window by how much of it
-- still overlaps the sliding one. Rows outlive their window by one more (the next decision
-- reads them), then the sweeper removes them.
CREATE TABLE data.rate_limits (
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    key           text NOT NULL CHECK (octet_length(key) BETWEEN 1 AND 512),
    window_ms     bigint NOT NULL,
    window_start  bigint NOT NULL,
    hits          bigint NOT NULL DEFAULT 0,
    expires_at    timestamptz NOT NULL,
    PRIMARY KEY (project_id, key, window_ms, window_start)
);

CREATE INDEX rate_limits_expires_at_idx ON data.rate_limits (expires_at);

-- What a product backend adds to an audit entry it writes (`#[post(…, audit)]`, `cx.audit`):
-- small JSON, its own.
ALTER TABLE ops.audit ADD COLUMN details jsonb;

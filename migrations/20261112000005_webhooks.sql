-- Webhooks module (Phase 4a): signed HTTP callbacks from Floor to products, retried with backoff
-- for 24 hours (8 attempts), with a delivery log and redelivery.

CREATE SCHEMA IF NOT EXISTS webhooks;

CREATE TABLE webhooks.endpoints (
    id                 uuid PRIMARY KEY,
    project_id         uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    url                text NOT NULL CHECK (char_length(url) <= 2000),
    description        text NOT NULL DEFAULT '' CHECK (char_length(description) <= 200),
    -- Event types or patterns (device.*); empty = every event.
    events             text[] NOT NULL DEFAULT '{}',
    enabled            boolean NOT NULL DEFAULT true,
    -- The signing secret, sealed under the master key; the hint is its last 4 characters.
    key_id             smallint NOT NULL,
    secret             bytea NOT NULL,
    secret_hint        text NOT NULL,
    created_at         timestamptz NOT NULL DEFAULT now(),
    created_by         text NOT NULL,
    secret_rotated_at  timestamptz
);

CREATE INDEX endpoints_project_idx ON webhooks.endpoints (project_id);

CREATE TABLE webhooks.events (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    type        text NOT NULL CHECK (type ~ '^[a-z0-9_]+(\.[a-z0-9_]+)*$'),
    data        jsonb NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE webhooks.deliveries (
    id                uuid PRIMARY KEY,
    event_id          uuid NOT NULL REFERENCES webhooks.events (id) ON DELETE CASCADE,
    endpoint_id       uuid NOT NULL REFERENCES webhooks.endpoints (id) ON DELETE CASCADE,
    status            text NOT NULL
                      CHECK (status IN ('pending', 'delivering', 'delivered', 'retrying', 'failed')),
    attempts          integer NOT NULL DEFAULT 0,
    next_attempt_at   timestamptz,
    last_status_code  integer,
    last_error        text CHECK (char_length(last_error) <= 500),
    last_latency_ms   integer,
    last_response     text CHECK (char_length(last_response) <= 2048),
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    delivered_at      timestamptz
);

CREATE INDEX deliveries_due_idx ON webhooks.deliveries (next_attempt_at)
    WHERE status IN ('pending', 'retrying');
CREATE INDEX deliveries_endpoint_idx ON webhooks.deliveries (endpoint_id, created_at DESC);
CREATE INDEX deliveries_created_idx ON webhooks.deliveries (created_at DESC);

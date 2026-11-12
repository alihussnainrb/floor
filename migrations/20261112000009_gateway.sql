-- Gateway: which hostnames and paths go where (a product's upstream servers, floord itself,
-- MediaMTX, the MQTT broker, or a redirect), the TLS certificate of every routed hostname, and
-- requests per route per minute.
CREATE SCHEMA gateway;

CREATE TABLE gateway.routes (
    id            uuid PRIMARY KEY,
    hostname      text NOT NULL CHECK (hostname = lower(hostname)),
    path_prefix   text NOT NULL DEFAULT '/' CHECK (left(path_prefix, 1) = '/'),
    -- NULL for Floor's own hostnames. A project's route only serves while the hostname is still
    -- one of the project's (core.project_hostnames).
    project_id    uuid REFERENCES core.projects (id) ON DELETE CASCADE,
    kind          text NOT NULL CHECK (kind IN ('upstream', 'floor', 'media', 'mqtt', 'redirect')),
    upstreams     text[] NOT NULL DEFAULT '{}',
    redirect_to   text,
    strip_prefix  boolean NOT NULL DEFAULT false,
    -- Requests per minute from one client address.
    rate_limit    integer CHECK (rate_limit > 0),
    enabled       boolean NOT NULL DEFAULT true,
    note          text NOT NULL DEFAULT '',
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (hostname, path_prefix)
);
CREATE INDEX routes_project_id_idx ON gateway.routes (project_id);

-- One certificate per hostname. The private key is sealed under the master key.
CREATE TABLE gateway.certificates (
    hostname        text PRIMARY KEY CHECK (hostname = lower(hostname)),
    status          text NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'issuing', 'active', 'failed')),
    issuer          text,
    chain_pem       text,
    key_id          smallint,
    key_sealed      bytea,
    not_before      timestamptz,
    not_after       timestamptz,
    attempts        integer NOT NULL DEFAULT 0,
    last_error      text,
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    issued_at       timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

-- The ACME account per certificate authority, sealed.
CREATE TABLE gateway.acme_accounts (
    directory   text PRIMARY KEY,
    key_id      smallint NOT NULL,
    credentials bytea NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- Requests per route per minute, kept 14 days.
CREATE TABLE gateway.traffic (
    route_id      uuid NOT NULL REFERENCES gateway.routes (id) ON DELETE CASCADE,
    minute        timestamptz NOT NULL,
    requests      integer NOT NULL,
    client_errors integer NOT NULL,
    server_errors integer NOT NULL,
    limited       integer NOT NULL,
    bytes_out     bigint NOT NULL,
    total_ms      bigint NOT NULL,
    slowest_ms    integer NOT NULL,
    PRIMARY KEY (route_id, minute)
);
CREATE INDEX traffic_minute_idx ON gateway.traffic (minute);

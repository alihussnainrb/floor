-- Releases: firmware and edge AI models, signed in product CI and verified by Floor against the
-- project's registered keys, then rolled out to a device type in rings.
CREATE SCHEMA releases;

-- P-256 public keys that sign a project's releases (the private keys stay in CI).
CREATE TABLE releases.signing_keys (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9._-]{0,62}$'),
    public_key  text NOT NULL,
    fingerprint text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    revoked_at  timestamptz,
    UNIQUE (project_id, name)
);

CREATE TABLE releases.releases (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    -- The device type it is for: devices whose `kind` matches.
    target      text NOT NULL CHECK (target ~ '^[a-z0-9][a-z0-9._-]{0,39}$'),
    kind        text NOT NULL CHECK (kind IN ('firmware', 'model')),
    version     text NOT NULL CHECK (version ~ '^[A-Za-z0-9][A-Za-z0-9._+-]{0,63}$'),
    channel     text NOT NULL DEFAULT 'stable' CHECK (channel IN ('stable', 'beta')),
    notes       text NOT NULL DEFAULT '',
    size_bytes  bigint NOT NULL CHECK (size_bytes > 0),
    sha256      text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    signature   bytea NOT NULL,
    -- Key in the project's blob storage.
    blob_key    text NOT NULL,
    status      text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'verified', 'rejected')),
    problem     text,
    key_id      uuid REFERENCES releases.signing_keys (id) ON DELETE SET NULL,
    uploaded_by text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    verified_at timestamptz,
    UNIQUE (project_id, target, kind, version)
);

CREATE TABLE releases.rollouts (
    release_id      uuid PRIMARY KEY REFERENCES releases.releases (id) ON DELETE CASCADE,
    state           text NOT NULL CHECK (state IN ('rolling', 'paused', 'complete', 'aborted')),
    -- Cumulative percentages, ending at 100.
    rings           integer[] NOT NULL,
    ring            integer NOT NULL DEFAULT 1,
    ring_started_at timestamptz NOT NULL DEFAULT now(),
    -- When every device of the current ring finished; the soak counts from here.
    ring_done_at    timestamptz,
    soak_minutes    integer NOT NULL CHECK (soak_minutes BETWEEN 0 AND 10080),
    fail_percent    integer NOT NULL CHECK (fail_percent BETWEEN 1 AND 100),
    install_minutes integer NOT NULL CHECK (install_minutes BETWEEN 1 AND 1440),
    started_by      text NOT NULL,
    started_at      timestamptz NOT NULL DEFAULT now(),
    paused_reason   text,
    -- Failures accepted when it was last resumed: the threshold counts from here.
    base_failed     integer NOT NULL DEFAULT 0,
    base_attempted  integer NOT NULL DEFAULT 0,
    finished_at     timestamptz
);

-- Every device a rollout covers, its ring and how far it got.
CREATE TABLE releases.targets (
    release_id   uuid NOT NULL REFERENCES releases.releases (id) ON DELETE CASCADE,
    device_id    uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    ring         integer NOT NULL,
    state        text NOT NULL DEFAULT 'waiting'
                 CHECK (state IN ('waiting', 'offered', 'downloading', 'installing', 'installed', 'failed')),
    progress     integer,
    from_version text,
    error        text,
    offered_at   timestamptz,
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (release_id, device_id)
);
CREATE INDEX targets_device_idx ON releases.targets (device_id);

CREATE TABLE releases.events (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    release_id uuid NOT NULL REFERENCES releases.releases (id) ON DELETE CASCADE,
    at         timestamptz NOT NULL DEFAULT now(),
    message    text NOT NULL,
    actor      text
);
CREATE INDEX events_release_idx ON releases.events (release_id, id DESC);

-- Media: cameras (streams a project's devices push to MediaMTX), viewer leases that make
-- on-demand cameras push while someone watches, and recorded segments kept in object storage.
CREATE SCHEMA media;

CREATE TABLE media.cameras (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    device_id   uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    label       text NOT NULL DEFAULT '' CHECK (char_length(label) <= 100),
    -- Sub-path under the device: the MediaMTX path is <project>/<hardware id>/<stream>.
    stream      text NOT NULL CHECK (stream ~ '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$'),
    on_demand   boolean NOT NULL DEFAULT true,
    record      boolean NOT NULL DEFAULT false,
    record_days integer NOT NULL DEFAULT 7 CHECK (record_days BETWEEN 1 AND 365),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, name),
    UNIQUE (device_id, stream)
);

CREATE TABLE media.leases (
    id         uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    viewer     text NOT NULL DEFAULT '',
    held_by    text NOT NULL,
    pinned     boolean NOT NULL DEFAULT false,
    -- NULL while pinned.
    expires_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    ended_at   timestamptz
);
CREATE INDEX leases_open_idx ON media.leases (expires_at) WHERE ended_at IS NULL;

CREATE TABLE media.lease_cameras (
    lease_id  uuid NOT NULL REFERENCES media.leases (id) ON DELETE CASCADE,
    camera_id uuid NOT NULL REFERENCES media.cameras (id) ON DELETE CASCADE,
    PRIMARY KEY (lease_id, camera_id)
);
CREATE INDEX lease_cameras_camera_idx ON media.lease_cameras (camera_id);

CREATE TABLE media.recordings (
    id         uuid PRIMARY KEY,
    camera_id  uuid NOT NULL REFERENCES media.cameras (id) ON DELETE CASCADE,
    started_at timestamptz NOT NULL,
    size_bytes bigint NOT NULL,
    -- Key in the project's blob storage.
    key        text NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX recordings_camera_idx ON media.recordings (camera_id, started_at DESC);

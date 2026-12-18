-- Floor Connect: each shell someone opened on a device, who, when, for how long and how it ended.
CREATE TABLE devices.connect_sessions (
    id            uuid PRIMARY KEY,
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    device_id     uuid REFERENCES devices.devices (id) ON DELETE SET NULL,
    hardware_id   text NOT NULL,
    kind          text NOT NULL CHECK (kind IN ('shell')),
    actor         text NOT NULL,
    started_at    timestamptz NOT NULL DEFAULT now(),
    connected_at  timestamptz,
    ended_at      timestamptz,
    end_reason    text,
    -- Bytes typed (to the device) and printed (from it).
    bytes_in      bigint NOT NULL DEFAULT 0,
    bytes_out     bigint NOT NULL DEFAULT 0
);
CREATE INDEX connect_sessions_project_idx ON devices.connect_sessions (project_id, started_at DESC);
CREATE INDEX connect_sessions_device_idx ON devices.connect_sessions (project_id, hardware_id, started_at DESC);

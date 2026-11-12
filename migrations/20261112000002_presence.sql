-- Devices module (Phase 3a): presence and health, fed by floord's MQTT bridge (EMQX client
-- events, reconciled against EMQX's client list) and each device's <project>/<device>/health.

ALTER TABLE devices.devices
    ADD COLUMN online        boolean NOT NULL DEFAULT false,
    ADD COLUMN connected_at  timestamptz,
    ADD COLUMN last_seen_at  timestamptz,
    ADD COLUMN client_ip     text CHECK (char_length(client_ip) <= 64),
    ADD COLUMN health        jsonb,
    ADD COLUMN health_at     timestamptz;

-- Every change between online and offline, for the connection history (kept 30 days).
CREATE TABLE devices.presence_events (
    id         bigserial PRIMARY KEY,
    device_id  uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    at         timestamptz NOT NULL,
    online     boolean NOT NULL,
    reason     text CHECK (char_length(reason) <= 100)
);

CREATE INDEX presence_events_device_at_idx ON devices.presence_events (device_id, at);

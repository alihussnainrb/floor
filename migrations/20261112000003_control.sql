-- Devices module (Phase 3b): desired vs reported configuration, and commands with acks.
-- Floor publishes the desired config retained on <project>/<device>/config and commands on
-- <project>/<device>/cmd; the device reports its config on .../state and answers on .../cmd/ack.

ALTER TABLE devices.devices
    ADD COLUMN desired          jsonb NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN desired_version  integer NOT NULL DEFAULT 0,
    ADD COLUMN desired_at       timestamptz,
    ADD COLUMN desired_by       text,
    ADD COLUMN reported         jsonb,
    ADD COLUMN reported_at      timestamptz;

CREATE TABLE devices.commands (
    id            uuid PRIMARY KEY,
    device_id     uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    args          jsonb NOT NULL DEFAULT '{}'::jsonb,
    status        text NOT NULL CHECK (status IN ('sent', 'acked', 'failed', 'timed_out')),
    timeout_secs  integer NOT NULL CHECK (timeout_secs BETWEEN 1 AND 3600),
    sent_at       timestamptz NOT NULL DEFAULT now(),
    sent_by       text NOT NULL,
    answered_at   timestamptz,
    result        jsonb,
    error         text CHECK (char_length(error) <= 2000)
);

CREATE INDEX commands_device_sent_idx ON devices.commands (device_id, sent_at DESC);
CREATE INDEX commands_waiting_idx ON devices.commands (sent_at) WHERE status = 'sent';

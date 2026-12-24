-- A device that publishes faster than Floor takes messages from one client: when it was last
-- made to wait (QoS 1, nothing lost), and what was dropped (QoS 0).
ALTER TABLE devices.devices
    ADD COLUMN slowed_at        timestamptz,
    ADD COLUMN dropped_at       timestamptz,
    -- All its QoS 0 messages dropped so far.
    ADD COLUMN dropped_messages bigint NOT NULL DEFAULT 0;

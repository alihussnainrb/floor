-- Push notifications (Phase 4d) through Expo's push service: products register their app's
-- Expo push tokens per user, then send with the same messages API as email and WhatsApp.

ALTER TABLE notify.messages DROP CONSTRAINT messages_channel_check,
    ADD CONSTRAINT messages_channel_check CHECK (channel IN ('email', 'whatsapp', 'push'));
ALTER TABLE notify.templates DROP CONSTRAINT templates_channel_check,
    ADD CONSTRAINT templates_channel_check CHECK (channel IN ('email', 'whatsapp', 'push'));

-- A push message's JSON data, handed to the app with the notification.
ALTER TABLE notify.messages ADD COLUMN data jsonb;

CREATE TABLE notify.push_tokens (
    id               uuid PRIMARY KEY,
    project_id       uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    token            text NOT NULL,
    -- The product's own id for the person (`user:<ref>` when sending).
    user_ref         text NOT NULL CHECK (char_length(user_ref) BETWEEN 1 AND 200),
    platform         text CHECK (platform IN ('ios', 'android', 'web')),
    device           text NOT NULL DEFAULT '' CHECK (char_length(device) <= 100),
    created_at       timestamptz NOT NULL DEFAULT now(),
    last_seen_at     timestamptz NOT NULL DEFAULT now(),
    -- Set when Expo says the app is gone from the device (DeviceNotRegistered).
    disabled_at      timestamptz,
    disabled_reason  text,
    UNIQUE (project_id, token)
);

CREATE INDEX push_tokens_user_idx ON notify.push_tokens (project_id, user_ref)
    WHERE disabled_at IS NULL;

-- One row per device a push message went to: Expo's ticket, then its receipt.
CREATE TABLE notify.push_deliveries (
    id          uuid PRIMARY KEY,
    message_id  uuid NOT NULL REFERENCES notify.messages (id) ON DELETE CASCADE,
    token_id    uuid REFERENCES notify.push_tokens (id) ON DELETE SET NULL,
    token       text NOT NULL,
    ticket_id   text,
    status      text NOT NULL CHECK (status IN ('sent', 'delivered', 'failed')),
    error       text,
    created_at  timestamptz NOT NULL DEFAULT now(),
    receipt_at  timestamptz
);

CREATE INDEX push_deliveries_message_idx ON notify.push_deliveries (message_id);
CREATE INDEX push_deliveries_pending_idx ON notify.push_deliveries (created_at)
    WHERE status = 'sent' AND ticket_id IS NOT NULL;

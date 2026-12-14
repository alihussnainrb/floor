-- WhatsApp comes back as a channel, through the project's own providers: each WhatsApp number is
-- an `openwa` provider (main, backup or off) linked through the OpenWA service Floor runs, with
-- its warm-up, daily cap, pacing and quiet hours in notify.wa_numbers. Images and documents that
-- come in are kept, sealed under the project's key, in notify.media for a while.

ALTER TABLE notify.messages DROP CONSTRAINT messages_channel_check,
    ADD CONSTRAINT messages_channel_check CHECK (channel IN ('email', 'sms', 'push', 'whatsapp'));
ALTER TABLE notify.templates DROP CONSTRAINT templates_channel_check,
    ADD CONSTRAINT templates_channel_check CHECK (channel IN ('email', 'sms', 'push', 'whatsapp'));
ALTER TABLE notify.providers DROP CONSTRAINT providers_channel_check,
    ADD CONSTRAINT providers_channel_check CHECK (channel IN ('email', 'sms', 'push', 'whatsapp'));
ALTER TABLE notify.providers DROP CONSTRAINT providers_kind_check,
    ADD CONSTRAINT providers_kind_check CHECK (kind IN ('smtp', 'resend', 'ses', 'postmark', 'twilio',
                                                        'vonage', 'webhook', 'expo', 'fcm', 'apns',
                                                        'openwa'));

CREATE TABLE notify.wa_numbers (
    -- The number is this provider; it goes when the provider does.
    provider_id         uuid PRIMARY KEY REFERENCES notify.providers (id) ON DELETE CASCADE,
    -- OpenWA's session.
    session_id          text NOT NULL UNIQUE,
    session_name        text NOT NULL,
    -- OpenWA's own status: created | initializing | qr_ready | authenticating | ready |
    -- disconnected | action_required | failed.
    link_status         text NOT NULL DEFAULT 'created',
    -- Floor's view: waiting to be linked, linked, trying to reconnect, gave up reconnecting,
    -- unlinked by WhatsApp, or restricted (banned).
    state               text NOT NULL DEFAULT 'pending_link'
                        CHECK (state IN ('pending_link', 'linked', 'reconnecting', 'disconnected', 'logged_out', 'banned')),
    phone               text,
    push_name           text,
    last_error          text,
    linked_at           timestamptz,
    disconnected_at     timestamptz,
    reconnect_attempts  integer NOT NULL DEFAULT 0,
    -- Warm-up: the cap rises day by day from this moment; NULL until it's set up.
    warmup_starts_at    timestamptz,
    warmup_skipped      boolean NOT NULL DEFAULT false,
    -- The daily cap once warmed up.
    full_cap            integer NOT NULL DEFAULT 1000 CHECK (full_cap BETWEEN 1 AND 100000),
    quiet_hours         boolean NOT NULL DEFAULT true,
    pause_on_failures   boolean NOT NULL DEFAULT true,
    paused              boolean NOT NULL DEFAULT false,
    paused_reason       text,
    -- Pacing: the number's next send waits until then.
    next_send_at        timestamptz NOT NULL DEFAULT now(),
    last_activity_at    timestamptz
);

-- Acks find their message by OpenWA's message id; a message that comes in is stored once.
CREATE INDEX messages_provider_ref_idx ON notify.messages (provider_ref)
    WHERE channel = 'whatsapp' AND provider_ref IS NOT NULL;
CREATE UNIQUE INDEX messages_inbound_whatsapp_ref_key ON notify.messages (provider_ref)
    WHERE channel = 'whatsapp' AND direction = 'in' AND provider_ref IS NOT NULL;
-- "Sent today" and the 7-day counts per number.
CREATE INDEX messages_provider_idx ON notify.messages (provider_id, created_at DESC)
    WHERE provider_id IS NOT NULL;

-- Files that came in with messages (WhatsApp images and documents). The bytes are sealed under
-- the project's key (they may hold people's ID numbers and phones), served only to the project
-- itself through its API, and deleted at `expires_at`.
CREATE TABLE notify.media (
    id            uuid PRIMARY KEY,
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    message_id    uuid REFERENCES notify.messages (id) ON DELETE SET NULL,
    mimetype      text NOT NULL,
    filename      text,
    size          bigint NOT NULL CHECK (size >= 0),
    sha256        text NOT NULL,
    key_id        smallint NOT NULL,
    bytes         bytea NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL
);

CREATE INDEX media_project_idx ON notify.media (project_id, created_at DESC);
CREATE INDEX media_expires_idx ON notify.media (expires_at);

-- The built-in alert on WhatsApp numbers, as before.
INSERT INTO ops.alert_rules
    (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, builtin)
VALUES
    ('WhatsApp number disconnected',
     'A WhatsApp number lost its session; messages queue for its backup.',
     'floor_whatsapp_number_connected == 0', 5, 'critical',
     '{{label}} ({{number}}) in {{project}} is {{status}}', true, false, true)
ON CONFLICT (name) DO NOTHING;

-- Messaging is three channels, email, SMS and push, each sent through providers the project
-- adds (SMTP, Resend, SES, Postmark; Twilio, Vonage, its own endpoint; Expo, Firebase, Apple).
-- WhatsApp through self-hosted OpenWA numbers is gone, with its messages and templates.

DELETE FROM notify.messages WHERE channel = 'whatsapp';
DELETE FROM notify.templates WHERE channel = 'whatsapp';

DROP INDEX IF EXISTS notify.messages_inbound_whatsapp_ref_key;
DROP INDEX IF EXISTS notify.messages_provider_ref_idx;
DROP INDEX IF EXISTS notify.messages_number_idx;
ALTER TABLE notify.messages DROP COLUMN number_id;
DROP TABLE notify.wa_numbers;

ALTER TABLE notify.messages DROP CONSTRAINT messages_channel_check,
    ADD CONSTRAINT messages_channel_check CHECK (channel IN ('email', 'sms', 'push'));
ALTER TABLE notify.templates DROP CONSTRAINT templates_channel_check,
    ADD CONSTRAINT templates_channel_check CHECK (channel IN ('email', 'sms', 'push'));

CREATE TABLE notify.providers (
    id            uuid PRIMARY KEY,
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    channel       text NOT NULL CHECK (channel IN ('email', 'sms', 'push')),
    kind          text NOT NULL CHECK (kind IN ('smtp', 'resend', 'ses', 'postmark', 'twilio',
                                                'vonage', 'webhook', 'expo', 'fcm', 'apns')),
    name          text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    role          text NOT NULL DEFAULT 'main' CHECK (role IN ('main', 'backup', 'off')),
    -- What isn't secret (addresses, hosts, account ids), shown in the console.
    settings      jsonb NOT NULL DEFAULT '{}',
    -- A JSON object of the secret settings, sealed under the master key.
    secret_key_id smallint,
    secret        bytea,
    checked_at    timestamptz,
    check_error   text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    created_by    text NOT NULL
);

CREATE INDEX providers_project_idx ON notify.providers (project_id, channel);
-- Email and SMS have one main and one backup at most; push one provider per service.
CREATE UNIQUE INDEX providers_main_key ON notify.providers (project_id, channel)
    WHERE role = 'main' AND channel <> 'push';
CREATE UNIQUE INDEX providers_backup_key ON notify.providers (project_id, channel)
    WHERE role = 'backup';
CREATE UNIQUE INDEX providers_push_key ON notify.providers (project_id, kind)
    WHERE role = 'main' AND channel = 'push';

-- The provider a message went out through; `builtin` for a project's email through Floor's
-- relay, which counts against a monthly allowance per project.
ALTER TABLE notify.messages
    ADD COLUMN provider_id uuid REFERENCES notify.providers (id) ON DELETE SET NULL,
    ADD COLUMN builtin boolean NOT NULL DEFAULT false;
CREATE INDEX messages_builtin_idx ON notify.messages (project_id, created_at) WHERE builtin;
-- Until now every project's email went through the relay.
UPDATE notify.messages SET builtin = true WHERE channel = 'email' AND project_id IS NOT NULL;

ALTER TABLE notify.push_tokens
    ADD COLUMN kind text NOT NULL DEFAULT 'expo' CHECK (kind IN ('expo', 'fcm', 'apns'));
ALTER TABLE notify.push_deliveries
    ADD COLUMN provider_id uuid REFERENCES notify.providers (id) ON DELETE SET NULL;

-- Its built-in alert has nothing to watch any more.
DELETE FROM ops.alert_rules WHERE builtin AND expr = 'floor_whatsapp_number_connected == 0';

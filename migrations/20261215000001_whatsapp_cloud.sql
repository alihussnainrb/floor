-- WhatsApp numbers go through Meta's WhatsApp Business Platform (the Cloud API) instead of
-- OpenWA. Each number is a `whatsapp_cloud` provider: its phone number id, business account id
-- and webhook verify token are settings, its access token and app secret are sealed secrets, and
-- what Meta says about the number is kept in notify.wa_cloud.
--
-- Nothing is deleted. `openwa` providers (and their notify.wa_numbers rows) stay as they were,
-- switched off: Floor no longer sends through them or lists them, and their messages stay in
-- the log.

ALTER TABLE notify.providers DROP CONSTRAINT providers_kind_check,
    ADD CONSTRAINT providers_kind_check CHECK (kind IN ('smtp', 'resend', 'ses', 'postmark', 'twilio',
                                                        'vonage', 'webhook', 'expo', 'fcm', 'apns',
                                                        'openwa', 'whatsapp_cloud'));

UPDATE notify.providers SET role = 'off', updated_at = now()
 WHERE kind = 'openwa' AND role <> 'off';

CREATE TABLE notify.wa_cloud (
    -- The number is this provider; it goes when the provider does.
    provider_id           uuid PRIMARY KEY REFERENCES notify.providers (id) ON DELETE CASCADE,
    -- Meta's id for the number. Webhooks are routed by it, so one number is one provider.
    phone_number_id       text NOT NULL UNIQUE,
    waba_id               text NOT NULL,
    -- What Meta said the last time Floor asked (GET /{phone_number_id}).
    display_phone_number  text,
    verified_name         text,
    quality_rating        text,
    meta_status           text,
    name_status           text,
    code_verification     text,
    last_error            text,
    checked_at            timestamptz,
    -- Meta verified the callback URL (its GET challenge with the verify token).
    webhook_verified_at   timestamptz,
    -- Floor subscribed the app to the business account's webhooks.
    subscribed_at         timestamptz,
    -- A signed webhook came in for the number.
    last_event_at         timestamptz
);

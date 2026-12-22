-- An authenticator app being set up is kept apart from the one in use, until a code from it
-- checks out. Closing the page half way changes nothing: the old app, if any, still works.
ALTER TABLE identity.superusers
    ADD COLUMN totp_pending_sealed bytea,
    ADD COLUMN totp_pending_key_id smallint,
    ADD CHECK ((totp_pending_sealed IS NULL) = (totp_pending_key_id IS NULL));

-- A set-up that was never finished (before this, it sat where the confirmed one goes).
UPDATE identity.superusers
   SET totp_secret_sealed = NULL, totp_key_id = NULL, totp_last_step = NULL
 WHERE totp_confirmed_at IS NULL;

ALTER TABLE identity.superusers
    ADD CHECK (totp_confirmed_at IS NULL OR totp_secret_sealed IS NOT NULL);

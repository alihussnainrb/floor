-- Signing the floor CLI in from a browser, for people with no password (passkeys, email links,
-- GitHub): `floor login` asks for a sign-in, shows a short code and opens the console; the
-- person signed in there types the code and approves; the CLI picks up an access token.
-- The CLI's own secret (device_hash) and the code are both kept, the secret only as a SHA-256.
CREATE TABLE identity.cli_logins (
    id            uuid PRIMARY KEY,
    -- What the person types in the console, such as "BKQT-MWZR" (stored without the dash).
    user_code     text NOT NULL UNIQUE CHECK (user_code ~ '^[A-Z]{8}$'),
    device_hash   bytea NOT NULL UNIQUE,
    -- The machine's name as the CLI tells it, shown when approving.
    host          text NOT NULL CHECK (char_length(host) BETWEEN 1 AND 100),
    user_id       uuid REFERENCES identity.users (id) ON DELETE CASCADE,
    approved_at   timestamptz,
    denied_at     timestamptz,
    -- The CLI picked up its token: it can't get another from this sign-in.
    picked_up_at  timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL
);
CREATE INDEX cli_logins_expires_at ON identity.cli_logins (expires_at);

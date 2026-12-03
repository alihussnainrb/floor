-- More ways for operators to sign in to the console: passkeys, a link by email (15 minutes)
-- and GitHub.

-- Passkeys (WebAuthn, ES256). The private key never leaves the operator's device.
CREATE TABLE identity.passkeys (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    credential_id   bytea NOT NULL UNIQUE,
    -- SEC1 uncompressed P-256 point.
    public_key      bytea NOT NULL,
    sign_count      bigint NOT NULL DEFAULT 0,
    name            text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    -- Synced (iCloud Keychain, Google Password Manager, a password manager) or not.
    backup_eligible boolean NOT NULL DEFAULT false,
    backed_up       boolean NOT NULL DEFAULT false,
    transports      text[] NOT NULL DEFAULT '{}',
    created_at      timestamptz NOT NULL DEFAULT now(),
    last_used_at    timestamptz
);
CREATE INDEX passkeys_user_idx ON identity.passkeys (user_id);

-- One-time state between two steps of a sign-in: a WebAuthn challenge, a GitHub `state`, or
-- the code the console trades for a session after GitHub sends the browser back.
CREATE TABLE identity.sign_in_states (
    id          uuid PRIMARY KEY,
    kind        text NOT NULL CHECK (kind IN ('passkey_register', 'passkey', 'github', 'github_done')),
    secret_hash bytea NOT NULL UNIQUE,
    -- The operator adding a passkey, or the one GitHub signed in.
    user_id     uuid REFERENCES identity.users (id) ON DELETE CASCADE,
    -- WebAuthn: the challenge. GitHub: the PKCE verifier, where to send the browser back and
    -- whether to keep the session.
    data        jsonb NOT NULL DEFAULT '{}',
    created_at  timestamptz NOT NULL DEFAULT now(),
    expires_at  timestamptz NOT NULL
);
CREATE INDEX sign_in_states_expires_idx ON identity.sign_in_states (expires_at);

-- Accounts elsewhere an operator signs in with. Linked the first time, by a verified email
-- that matches the operator's.
CREATE TABLE identity.external_accounts (
    provider    text NOT NULL CHECK (provider IN ('github')),
    subject     text NOT NULL,
    user_id     uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    login       text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    PRIMARY KEY (provider, subject)
);
CREATE INDEX external_accounts_user_idx ON identity.external_accounts (user_id);

-- Sign-in links, emailed, valid 15 minutes.
ALTER TABLE identity.links DROP CONSTRAINT links_kind_check;
ALTER TABLE identity.links ADD CONSTRAINT links_kind_check
    CHECK (kind IN ('invite', 'reset', 'sign_in'));

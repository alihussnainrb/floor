-- Super users: the people who run Floor, signed in to the admin panel on its own host
-- (admin.usefloor.dev). They are their own accounts, apart from `identity.users`, so a customer
-- account can never become one by a flag, and a super user's session or token never works on a
-- customer's projects. See docs/admin.md.
--
-- This migration makes the tables and copies today's operators into them. Code still signs
-- operators in the old way until the super user sign-in ships (YAR-105); that change ends the
-- old operator sessions and tokens. `users.operator` stays until a later migration drops it.

CREATE TABLE identity.superusers (
    id                 uuid PRIMARY KEY,
    -- Unique among super users only: the same address may also have a customer account.
    email              text NOT NULL UNIQUE CHECK (email = lower(email) AND position('@' IN email) > 1),
    name               text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    status             text NOT NULL DEFAULT 'invited' CHECK (status IN ('invited', 'active', 'disabled')),
    -- argon2id PHC string; none until an invite is used (or for passkey and GitHub only).
    password_hash      text,
    -- The TOTP secret, sealed under the master key like other secrets at rest.
    totp_secret_sealed bytea,
    totp_key_id        smallint,
    totp_confirmed_at  timestamptz,
    -- The last 30-second step a code was used for: a code works once.
    totp_last_step     bigint,
    -- GitHub's numeric user id and login, for signing in with GitHub.
    github_id          text UNIQUE,
    github_login       text,
    created_by         text,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    last_sign_in_at    timestamptz,
    -- The operator account this super user was copied from (null for new ones).
    migrated_from_user uuid UNIQUE REFERENCES identity.users (id) ON DELETE SET NULL,
    CHECK ((totp_secret_sealed IS NULL) = (totp_key_id IS NULL))
);

-- Admin panel sessions (`fsu_…`). Only a SHA-256 of the token is kept. 12 hours at most, and
-- 30 minutes idle. Until `mfa_at` is set (the second factor checked) a session can only finish
-- signing in, and lasts 10 minutes.
CREATE TABLE identity.superuser_sessions (
    id           uuid PRIMARY KEY,
    superuser_id uuid NOT NULL REFERENCES identity.superusers (id) ON DELETE CASCADE,
    token_hash   bytea NOT NULL UNIQUE,
    user_agent   text,
    ip           inet,
    mfa_at       timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    CHECK (expires_at <= created_at + interval '12 hours')
);
CREATE INDEX superuser_sessions_superuser_idx ON identity.superuser_sessions (superuser_id);
CREATE INDEX superuser_sessions_expires_idx ON identity.superuser_sessions (expires_at);

-- Passkeys, the same shape as `identity.passkeys`.
CREATE TABLE identity.superuser_passkeys (
    id              uuid PRIMARY KEY,
    superuser_id    uuid NOT NULL REFERENCES identity.superusers (id) ON DELETE CASCADE,
    credential_id   bytea NOT NULL UNIQUE,
    public_key      bytea NOT NULL,
    sign_count      bigint NOT NULL DEFAULT 0,
    name            text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    backup_eligible boolean NOT NULL DEFAULT false,
    backed_up       boolean NOT NULL DEFAULT false,
    transports      text[] NOT NULL DEFAULT '{}',
    created_at      timestamptz NOT NULL DEFAULT now(),
    last_used_at    timestamptz
);
CREATE INDEX superuser_passkeys_superuser_idx ON identity.superuser_passkeys (superuser_id);

-- Access tokens for the CLI and scripts (`fsa_…`). Every one expires, 90 days at most. `areas`
-- works like `identity.access_tokens.areas` (null: every area at `scope`).
CREATE TABLE identity.superuser_tokens (
    id           uuid PRIMARY KEY,
    superuser_id uuid NOT NULL REFERENCES identity.superusers (id) ON DELETE CASCADE,
    name         text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    prefix       text NOT NULL,
    token_hash   bytea NOT NULL UNIQUE,
    scope        text NOT NULL CHECK (scope IN ('read', 'write')),
    areas        jsonb CHECK (areas IS NULL OR (jsonb_typeof(areas) = 'object' AND areas <> '{}')),
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    expires_at   timestamptz NOT NULL,
    revoked_at   timestamptz,
    CHECK (expires_at <= created_at + interval '90 days')
);
CREATE INDEX superuser_tokens_superuser_idx ON identity.superuser_tokens (superuser_id);

-- Invite and password reset links: 24 hours, used once. Only a SHA-256 is kept.
CREATE TABLE identity.superuser_links (
    id           uuid PRIMARY KEY,
    superuser_id uuid NOT NULL REFERENCES identity.superusers (id) ON DELETE CASCADE,
    kind         text NOT NULL CHECK (kind IN ('invite', 'reset')),
    token_hash   bytea NOT NULL UNIQUE,
    created_by   text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    used_at      timestamptz,
    CHECK (expires_at <= created_at + interval '24 hours')
);
CREATE INDEX superuser_links_superuser_idx ON identity.superuser_links (superuser_id);

-- Copy today's operators. A super user copied from an operator keeps that account's id, so
-- what refers to the person by id (conversations with Ask Floor, the audit log) still matches.
INSERT INTO identity.superusers
    (id, email, name, status, password_hash, created_by, created_at, updated_at, last_sign_in_at,
     migrated_from_user)
SELECT u.id, u.email, u.name, u.status, u.password_hash, 'migration', u.created_at, now(),
       u.last_sign_in_at, u.id
  FROM identity.users u
 WHERE u.operator;

INSERT INTO identity.superuser_passkeys
    (id, superuser_id, credential_id, public_key, sign_count, name, backup_eligible, backed_up,
     transports, created_at, last_used_at)
SELECT p.id, s.id, p.credential_id, p.public_key, p.sign_count, p.name, p.backup_eligible,
       p.backed_up, p.transports, p.created_at, p.last_used_at
  FROM identity.passkeys p
  JOIN identity.superusers s ON s.migrated_from_user = p.user_id;

UPDATE identity.superusers s
   SET github_id = e.subject, github_login = e.login
  FROM identity.external_accounts e
 WHERE e.provider = 'github' AND e.user_id = s.migrated_from_user;

-- Their own account stays, as a member of Floor's own team, so Floor's projects stay reachable
-- from the console. A team role they already have is kept; otherwise they own Floor's team.
UPDATE identity.users u
   SET customer = true,
       org_id = COALESCE(u.org_id, o.id),
       team_role = COALESCE(u.team_role, 'owner'),
       updated_at = now()
  FROM identity.orgs o
 WHERE u.operator AND o.slug = 'floor';

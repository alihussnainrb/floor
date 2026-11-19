-- Auth: each project's own users and how they sign in (docs/auth.md). Apart from identity,
-- which holds Floor's operators and the console's sign-in.

CREATE SCHEMA IF NOT EXISTS auth;

-- A project's Auth settings. `methods` holds each sign-in method, off until turned on:
-- {"email_password": {"on": true, "confirm_email": true, "min_length": 10},
--  "username_password": {"on": false},
--  "email_code": {"on": true, "send": "code"},          -- code | link | both
--  "phone_code": {"on": false, "channel": "whatsapp"}}   -- whatsapp | sms
CREATE TABLE auth.settings (
    project_id      uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    methods         jsonb NOT NULL DEFAULT '{}',
    -- invite: only invited people; open: anyone; domains: anyone at signup_domains.
    signup          text NOT NULL DEFAULT 'invite' CHECK (signup IN ('invite', 'open', 'domains')),
    signup_domains  text[] NOT NULL DEFAULT '{}',
    -- The role a new account gets when sign-up makes it (null: none until the product gives one).
    signup_role     text,
    session_days    integer NOT NULL DEFAULT 30 CHECK (session_days BETWEEN 1 AND 365),
    -- Sign out after this long without a refresh; null: never.
    idle_minutes    integer CHECK (idle_minutes IS NULL OR idle_minutes BETWEEN 5 AND 43200),
    access_minutes  integer NOT NULL DEFAULT 60 CHECK (access_minutes BETWEEN 5 AND 1440),
    single_session  boolean NOT NULL DEFAULT false,
    invite_days     integer NOT NULL DEFAULT 7 CHECK (invite_days BETWEEN 1 AND 30),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    updated_by      text NOT NULL DEFAULT ''
);

-- A project's users. Each has at least one of email, username and phone; each is unique in the
-- project. `role` is one of the project's roles (identity.project_roles), checked by the app.
CREATE TABLE auth.users (
    id                  uuid PRIMARY KEY,
    project_id          uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    email               text CHECK (email = lower(email) AND position('@' IN email) > 1
                                    AND char_length(email) <= 254),
    username            text CHECK (username ~ '^[a-z0-9][a-z0-9._-]{1,62}$'),
    phone               text CHECK (phone ~ '^\+[1-9][0-9]{6,14}$'),
    name                text NOT NULL DEFAULT '' CHECK (char_length(name) <= 100),
    -- The product's own grouping of its users (a residency, a customer), as a slug.
    org                 text CHECK (org ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    role                text CHECK (role ~ '^[a-z][a-z0-9_-]{0,31}$'),
    status              text NOT NULL DEFAULT 'active'
                        CHECK (status IN ('invited', 'active', 'disabled')),
    -- PHC string ($argon2id$...); null for people who sign in only with codes.
    password_hash       text,
    email_confirmed_at  timestamptz,
    phone_confirmed_at  timestamptz,
    failed_attempts     integer NOT NULL DEFAULT 0,
    locked_until        timestamptz,
    created_by          text NOT NULL DEFAULT '',
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    last_sign_in_at     timestamptz,
    -- How they last signed in: email_password, username_password, email_code, phone_code.
    last_method         text,
    CONSTRAINT users_has_identifier CHECK (email IS NOT NULL OR username IS NOT NULL OR phone IS NOT NULL)
);

CREATE UNIQUE INDEX users_project_email_key ON auth.users (project_id, email) WHERE email IS NOT NULL;
CREATE UNIQUE INDEX users_project_username_key ON auth.users (project_id, username) WHERE username IS NOT NULL;
CREATE UNIQUE INDEX users_project_phone_key ON auth.users (project_id, phone) WHERE phone IS NOT NULL;
CREATE INDEX users_project_created_idx ON auth.users (project_id, created_at DESC);

-- One-time codes and links: a sign-in code, a magic link, confirming an email, a password
-- reset, an invite. Only SHA-256 hashes are stored.
CREATE TABLE auth.challenges (
    id           uuid PRIMARY KEY,
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    user_id      uuid REFERENCES auth.users (id) ON DELETE CASCADE,
    purpose      text NOT NULL CHECK (purpose IN ('sign_in', 'confirm', 'reset', 'invite')),
    channel      text NOT NULL CHECK (channel IN ('email', 'whatsapp', 'sms', 'none')),
    -- The email address or phone number it went to (for limits and for a code's check).
    destination  text NOT NULL,
    code_hash    bytea,
    link_hash    bytea CONSTRAINT challenges_link_hash_key UNIQUE,
    tries        integer NOT NULL DEFAULT 0,
    created_by   text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    used_at      timestamptz
);

CREATE INDEX challenges_destination_idx ON auth.challenges (project_id, destination, created_at DESC);

-- A sign-in: its refresh token rotates on every use; the one before is kept to spot a stolen
-- token used twice (which ends the session).
CREATE TABLE auth.sessions (
    id             uuid PRIMARY KEY,
    project_id     uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    user_id        uuid NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
    refresh_hash   bytea NOT NULL CONSTRAINT sessions_refresh_hash_key UNIQUE,
    previous_hash  bytea,
    method         text NOT NULL,
    user_agent     text,
    ip             text,
    created_at     timestamptz NOT NULL DEFAULT now(),
    last_used_at   timestamptz NOT NULL DEFAULT now(),
    expires_at     timestamptz NOT NULL,
    revoked_at     timestamptz
);

CREATE INDEX sessions_user_idx ON auth.sessions (user_id) WHERE revoked_at IS NULL;
CREATE INDEX sessions_previous_idx ON auth.sessions (previous_hash) WHERE previous_hash IS NOT NULL;

-- The key a project's apps send with every auth call. It is public (it names the project); a
-- project has one, rolled on demand.
CREATE TABLE auth.publishable_keys (
    project_id  uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    key         text NOT NULL CONSTRAINT publishable_keys_key_key UNIQUE,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- Where links in emails and sign-in redirects may send people back to: exact URLs, or a
-- prefix ending in `*`.
CREATE TABLE auth.redirect_urls (
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    url         text NOT NULL CHECK (char_length(url) BETWEEN 1 AND 500),
    note        text NOT NULL DEFAULT '' CHECK (char_length(note) <= 100),
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, url)
);

-- What happened, per user: sign-ins (and failures), codes sent, resets, role and status
-- changes. Kept 90 days.
CREATE TABLE auth.events (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    user_id     uuid REFERENCES auth.users (id) ON DELETE SET NULL,
    kind        text NOT NULL,
    detail      text NOT NULL DEFAULT '',
    ip          text,
    at          timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX events_project_at_idx ON auth.events (project_id, at DESC);
CREATE INDEX events_user_at_idx ON auth.events (user_id, at DESC);

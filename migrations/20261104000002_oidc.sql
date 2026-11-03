-- Identity, Phase 1b: Floor as an OpenID Connect provider for InLights products.

-- Console sessions (bearer tokens) and SSO sessions (the hosted sign-in cookie) share a table.
ALTER TABLE identity.sessions
    ADD COLUMN kind text NOT NULL DEFAULT 'console' CHECK (kind IN ('console', 'sso'));

-- ES256 keys that sign ID and access tokens. The private key is sealed with the floord master
-- key; retired keys stay in the JWKS for a while so tokens they signed still verify.
CREATE TABLE identity.signing_keys (
    kid          text PRIMARY KEY,
    alg          text NOT NULL DEFAULT 'ES256' CHECK (alg = 'ES256'),
    sealed_key   bytea NOT NULL,
    seal_key_id  smallint NOT NULL,
    public_jwk   jsonb NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    retired_at   timestamptz
);

CREATE TABLE identity.oidc_clients (
    id                         uuid PRIMARY KEY,
    project_id                 uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    client_id                  text NOT NULL CONSTRAINT oidc_clients_client_id_key UNIQUE
                               CHECK (client_id ~ '^[a-z][a-z0-9-]{1,62}[a-z0-9]$'),
    name                       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    kind                       text NOT NULL CHECK (kind IN ('web', 'native', 'service')),
    redirect_uris              text[] NOT NULL DEFAULT '{}',
    post_logout_redirect_uris  text[] NOT NULL DEFAULT '{}',
    -- SHA-256 of the client secret (service clients only).
    secret_hash                bytea,
    secret_rotated_at          timestamptz,
    created_at                 timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX oidc_clients_project_id_idx ON identity.oidc_clients (project_id);

-- An authorization request waiting for the user to sign in on the hosted page (10 minutes).
CREATE TABLE identity.oidc_requests (
    id              uuid PRIMARY KEY,
    client_id       uuid NOT NULL REFERENCES identity.oidc_clients (id) ON DELETE CASCADE,
    redirect_uri    text NOT NULL,
    scope           text NOT NULL,
    state           text,
    nonce           text,
    code_challenge  text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    expires_at      timestamptz NOT NULL
);

-- One-time authorization codes (60 seconds). Only a SHA-256 is stored.
CREATE TABLE identity.oidc_codes (
    code_hash       bytea PRIMARY KEY,
    client_id       uuid NOT NULL REFERENCES identity.oidc_clients (id) ON DELETE CASCADE,
    user_id         uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    redirect_uri    text NOT NULL,
    scope           text NOT NULL,
    nonce           text,
    code_challenge  text NOT NULL,
    auth_time       timestamptz NOT NULL,
    expires_at      timestamptz NOT NULL,
    used_at         timestamptz
);

-- Rotating refresh tokens. Each use issues a new token in the same family; presenting a used
-- token revokes the whole family (it has probably been stolen).
CREATE TABLE identity.refresh_tokens (
    id          uuid PRIMARY KEY,
    family_id   uuid NOT NULL,
    token_hash  bytea NOT NULL CONSTRAINT refresh_tokens_token_hash_key UNIQUE,
    client_id   uuid NOT NULL REFERENCES identity.oidc_clients (id) ON DELETE CASCADE,
    user_id     uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    scope       text NOT NULL,
    auth_time   timestamptz NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    expires_at  timestamptz NOT NULL,
    used_at     timestamptz,
    revoked_at  timestamptz
);

CREATE INDEX refresh_tokens_family_id_idx ON identity.refresh_tokens (family_id);
CREATE INDEX refresh_tokens_user_id_idx ON identity.refresh_tokens (user_id);

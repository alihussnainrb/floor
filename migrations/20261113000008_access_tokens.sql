-- Phase 11b: personal access tokens, and OAuth clients for AI tools (MCP).

-- An operator's long-lived token for scripts, CI and AI tools (`flp_…`). Only a SHA-256 is
-- kept. `read` tokens may only read (GET and HEAD); `write` tokens may do what their operator
-- can. A token stops when it expires, is revoked, or its operator is disabled.
CREATE TABLE identity.access_tokens (
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    prefix        text NOT NULL,
    token_hash    bytea NOT NULL CONSTRAINT access_tokens_token_hash_key UNIQUE,
    scope         text NOT NULL CHECK (scope IN ('read', 'write')),
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_used_at  timestamptz,
    expires_at    timestamptz,
    revoked_at    timestamptz,
    -- The AI tool (platform client) whose sign-in made this token, if one did.
    client_id     uuid
);

CREATE INDEX access_tokens_user_id_idx ON identity.access_tokens (user_id);

-- Platform clients belong to no project: AI tools that register themselves (OAuth dynamic
-- client registration) so an operator can sign them in to Floor's MCP server. Only operators
-- may sign in to them; a sign-in ends in an access token above.
ALTER TABLE identity.oidc_clients
    ALTER COLUMN project_id DROP NOT NULL,
    ADD COLUMN registered boolean NOT NULL DEFAULT false,
    ADD COLUMN last_used_at timestamptz,
    ADD CONSTRAINT oidc_clients_platform_native CHECK (project_id IS NOT NULL OR kind = 'native');

ALTER TABLE identity.access_tokens
    ADD CONSTRAINT access_tokens_client_id_fkey FOREIGN KEY (client_id)
        REFERENCES identity.oidc_clients (id) ON DELETE SET NULL;

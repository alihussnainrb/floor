-- AI tools (MCP clients) get a consent page: the person picks the projects, look only or look
-- and change, and how long the tool stays connected. The code carries those choices to the token.
ALTER TABLE identity.oidc_codes
    ADD COLUMN projects   text[],
    ADD COLUMN token_days integer;

-- A team's rules for AI tools: owners can hold every tool to look only, and get an email when
-- someone connects one.
ALTER TABLE identity.orgs
    ADD COLUMN ai_tools_look_only boolean NOT NULL DEFAULT false,
    ADD COLUMN ai_tools_notify    boolean NOT NULL DEFAULT true;

-- What each connected AI tool did through Floor's MCP server: one row per tool call, refused
-- ones too. Kept 30 days.
CREATE TABLE identity.ai_tool_calls (
    id        bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    token_id  uuid NOT NULL REFERENCES identity.access_tokens (id) ON DELETE CASCADE,
    at        timestamptz NOT NULL DEFAULT now(),
    tool      text NOT NULL,
    method    text NOT NULL,
    path      text NOT NULL,
    status    smallint NOT NULL
);
CREATE INDEX ai_tool_calls_token_at_idx ON identity.ai_tool_calls (token_id, at DESC);
CREATE INDEX ai_tool_calls_at_idx ON identity.ai_tool_calls (at);

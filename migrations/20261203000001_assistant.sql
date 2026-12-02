-- The console's assistant: each operator's conversations about Floor, and the changes it
-- proposed. A change only happens when the operator approves it, and then it goes through the
-- API with their token (audited as client `floor-assistant`).
CREATE SCHEMA assistant;

CREATE TABLE assistant.conversations (
    id            uuid PRIMARY KEY,
    -- The operator's; NULL for the admin token.
    user_id       uuid REFERENCES identity.users (id) ON DELETE CASCADE,
    -- The project it started on (a slug), or NULL for Floor itself.
    project       text,
    title         text NOT NULL,
    -- Tool results held back while proposals wait for the operator: Anthropic tool_result
    -- blocks, sent together once every proposal of the turn is decided.
    waiting       jsonb NOT NULL DEFAULT '[]',
    input_tokens  bigint NOT NULL DEFAULT 0,
    output_tokens bigint NOT NULL DEFAULT 0,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX conversations_user_idx ON assistant.conversations (user_id, updated_at DESC);

-- The conversation as the model sees it: Anthropic messages, content kept unchanged.
CREATE TABLE assistant.messages (
    conversation_id uuid NOT NULL REFERENCES assistant.conversations (id) ON DELETE CASCADE,
    seq             integer NOT NULL,
    role            text NOT NULL CHECK (role IN ('user', 'assistant')),
    content         jsonb NOT NULL,
    at              timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (conversation_id, seq)
);

CREATE TABLE assistant.proposals (
    conversation_id uuid NOT NULL REFERENCES assistant.conversations (id) ON DELETE CASCADE,
    tool_use_id     text NOT NULL,
    method          text NOT NULL,
    path            text NOT NULL,
    body            jsonb,
    title           text NOT NULL,
    explain         text NOT NULL,
    action          text NOT NULL,
    status          text NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'approved', 'failed', 'declined')),
    -- What Floor answered, or why nothing happened.
    result          text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    decided_at      timestamptz,
    PRIMARY KEY (conversation_id, tool_use_id)
);

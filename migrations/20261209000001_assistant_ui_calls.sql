-- The assistant's UI calls: tools that run in the operator's own browser, against the live
-- console page (snapshot, query, act, navigate). The browser defines them when it asks.
ALTER TABLE assistant.conversations ADD COLUMN ui_tools jsonb NOT NULL DEFAULT '[]';

-- A call waits here until the browser has run it and posts what happened.
CREATE TABLE assistant.ui_calls (
    conversation_id uuid NOT NULL REFERENCES assistant.conversations (id) ON DELETE CASCADE,
    tool_use_id     text NOT NULL,
    tool            text NOT NULL,
    input           jsonb NOT NULL,
    -- The line the console shows.
    label           text NOT NULL,
    status          text NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'done', 'failed', 'cancelled')),
    -- What the browser reported, or why nothing ran.
    result          text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    decided_at      timestamptz,
    PRIMARY KEY (conversation_id, tool_use_id)
);

-- AI: every model request and OCR image a project makes through Floor, and its monthly limits.
CREATE SCHEMA ai;

CREATE TABLE ai.usage (
    id            uuid PRIMARY KEY,
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    kind          text NOT NULL CHECK (kind IN ('chat', 'ocr')),
    provider      text NOT NULL,
    model         text NOT NULL,
    input_tokens  bigint NOT NULL DEFAULT 0,
    output_tokens bigint NOT NULL DEFAULT 0,
    images        integer NOT NULL DEFAULT 0,
    ms            bigint NOT NULL,
    ok            boolean NOT NULL,
    error         text,
    -- Who called: `service <client>`, an operator's email, `worker <name>`.
    caller        text NOT NULL,
    at            timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX usage_project_at_idx ON ai.usage (project_id, at DESC);
CREATE INDEX usage_at_idx ON ai.usage (at);

CREATE TABLE ai.limits (
    project_id     uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    monthly_tokens bigint CHECK (monthly_tokens > 0),
    monthly_images bigint CHECK (monthly_images > 0),
    updated_at     timestamptz NOT NULL DEFAULT now()
);

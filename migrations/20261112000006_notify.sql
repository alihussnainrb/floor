-- Notify module (Phase 4b): email through an SMTP relay, templates in English and Urdu, one
-- message log for every channel (WhatsApp joins in 4c), and a suppression list.

CREATE SCHEMA IF NOT EXISTS notify;

-- Sending domains. project_id NULL is the platform's own (no-reply@inlights.ai).
CREATE TABLE notify.email_domains (
    id             uuid PRIMARY KEY,
    project_id     uuid REFERENCES core.projects (id) ON DELETE CASCADE,
    domain         text NOT NULL UNIQUE CHECK (domain ~ '^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$'),
    dkim_selector  text NOT NULL DEFAULT 'floor',
    -- The DKIM private key (PKCS#1 PEM), sealed under the master key; the public half is what
    -- the DNS record must carry.
    key_id         smallint NOT NULL,
    dkim_key       bytea NOT NULL,
    dkim_public    text NOT NULL,
    -- Last DNS check: pass | missing | mismatch, and the DMARC policy found (none, quarantine,
    -- reject) or NULL when there is no record.
    spf            text NOT NULL DEFAULT 'missing' CHECK (spf IN ('pass', 'missing', 'mismatch')),
    dkim           text NOT NULL DEFAULT 'missing' CHECK (dkim IN ('pass', 'missing', 'mismatch')),
    dmarc_policy   text,
    checked_at     timestamptz,
    check_error    text,
    created_at     timestamptz NOT NULL DEFAULT now(),
    created_by     text NOT NULL
);

CREATE TABLE notify.email_senders (
    id          uuid PRIMARY KEY,
    project_id  uuid REFERENCES core.projects (id) ON DELETE CASCADE,
    domain_id   uuid NOT NULL REFERENCES notify.email_domains (id) ON DELETE CASCADE,
    address     text NOT NULL UNIQUE,
    name        text NOT NULL CHECK (char_length(name) <= 100),
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL
);

CREATE TABLE notify.templates (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9_]{0,63}$'),
    channel     text NOT NULL CHECK (channel IN ('email', 'whatsapp')),
    description text NOT NULL DEFAULT '',
    -- {"en": {"subject", "text", "html"}, "ur": {…}}
    content     jsonb NOT NULL,
    -- [{"name", "required", "sample"}]
    variables   jsonb NOT NULL DEFAULT '[]',
    version     integer NOT NULL DEFAULT 1,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    updated_by  text NOT NULL,
    UNIQUE (project_id, name)
);

CREATE TABLE notify.messages (
    id               uuid PRIMARY KEY,
    project_id       uuid REFERENCES core.projects (id) ON DELETE CASCADE,
    channel          text NOT NULL CHECK (channel IN ('email', 'whatsapp')),
    direction        text NOT NULL DEFAULT 'out' CHECK (direction IN ('out', 'in')),
    status           text NOT NULL
                     CHECK (status IN ('queued', 'sending', 'sent', 'delivered', 'read', 'failed', 'received')),
    to_addr          text NOT NULL,
    from_addr        text NOT NULL,
    from_name        text NOT NULL DEFAULT '',
    template         text,
    template_version integer,
    lang             text,
    subject          text,
    body_text        text NOT NULL DEFAULT '',
    body_html        text,
    idempotency_key  text,
    sent_by          text NOT NULL,
    attempts         integer NOT NULL DEFAULT 0,
    next_attempt_at  timestamptz,
    error            text,
    -- What the relay answered when it took the message (its queue ID).
    provider_ref     text,
    -- [{"status", "at", "note"}], oldest first.
    events           jsonb NOT NULL DEFAULT '[]',
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX messages_idempotency_idx ON notify.messages (project_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;
CREATE INDEX messages_due_idx ON notify.messages (next_attempt_at) WHERE status = 'queued';
CREATE INDEX messages_created_idx ON notify.messages (created_at DESC);
CREATE INDEX messages_project_idx ON notify.messages (project_id, created_at DESC);

-- Addresses Floor won't send to: hard bounces, complaints, or added by hand.
CREATE TABLE notify.suppressions (
    address     text PRIMARY KEY,
    reason      text NOT NULL CHECK (reason IN ('bounce', 'complaint', 'manual')),
    detail      text NOT NULL DEFAULT '',
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL
);

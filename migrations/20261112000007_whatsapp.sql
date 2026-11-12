-- WhatsApp numbers (Phase 4c): phones linked through the OpenWA sidecar, each with its own
-- warm-up, daily cap, pacing and quiet hours; backups take over when a project's primary can't
-- send. Messages are the same notify.messages rows as email.

CREATE TABLE notify.wa_numbers (
    id                  uuid PRIMARY KEY,
    -- NULL: linked but not assigned to a project yet.
    project_id          uuid REFERENCES core.projects (id) ON DELETE SET NULL,
    label               text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 80),
    purpose             text NOT NULL DEFAULT '' CHECK (char_length(purpose) <= 200),
    role                text NOT NULL DEFAULT 'primary' CHECK (role IN ('primary', 'backup')),
    -- OpenWA's session.
    session_id          text NOT NULL UNIQUE,
    session_name        text NOT NULL UNIQUE,
    -- OpenWA's own status: created | initializing | qr_ready | authenticating | ready |
    -- disconnected | action_required | failed.
    link_status         text NOT NULL DEFAULT 'created',
    -- Floor's view: waiting to be linked, linked, trying to reconnect, gave up reconnecting,
    -- unlinked by WhatsApp, or restricted (banned).
    state               text NOT NULL DEFAULT 'pending_link'
                        CHECK (state IN ('pending_link', 'linked', 'reconnecting', 'disconnected', 'logged_out', 'banned')),
    phone               text,
    push_name           text,
    last_error          text,
    linked_at           timestamptz,
    disconnected_at     timestamptz,
    reconnect_attempts  integer NOT NULL DEFAULT 0,
    -- Warm-up: the cap rises day by day from this moment; NULL until it's set up.
    warmup_starts_at    timestamptz,
    warmup_skipped      boolean NOT NULL DEFAULT false,
    -- The daily cap once warmed up.
    full_cap            integer NOT NULL DEFAULT 1000 CHECK (full_cap BETWEEN 1 AND 100000),
    quiet_hours         boolean NOT NULL DEFAULT true,
    pause_on_failures   boolean NOT NULL DEFAULT true,
    paused              boolean NOT NULL DEFAULT false,
    paused_reason       text,
    -- Pacing: the number's next send waits until then.
    next_send_at        timestamptz NOT NULL DEFAULT now(),
    last_activity_at    timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          text NOT NULL
);

CREATE INDEX wa_numbers_project_idx ON notify.wa_numbers (project_id, role);

-- number_id: the number a WhatsApp message went out on or came in to. sent_at: when it was
-- handed over, so "sent today" counts the day it left, not the day it was queued.
ALTER TABLE notify.messages
    ADD COLUMN number_id uuid REFERENCES notify.wa_numbers (id) ON DELETE SET NULL,
    ADD COLUMN sent_at timestamptz;

CREATE INDEX messages_number_idx ON notify.messages (number_id, created_at DESC);
-- Acks find their message by OpenWA's message id.
CREATE INDEX messages_provider_ref_idx ON notify.messages (provider_ref)
    WHERE channel = 'whatsapp' AND provider_ref IS NOT NULL;

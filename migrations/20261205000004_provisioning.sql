-- Provisioning: how a new device proves it belongs to a project.
--
-- Certificate authorities a project trusts; enrollment groups that admit devices (by a
-- certificate from one of those CAs, or by a claim code); quarantine for devices nothing
-- admitted (status 'pending', with why); keys and certificates a project refuses; and a log of
-- every provisioning attempt.

CREATE TABLE devices.certificate_authorities (
    id           uuid PRIMARY KEY,
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name         text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    -- The CA's certificate, DER.
    certificate  bytea NOT NULL CHECK (octet_length(certificate) <= 16384),
    -- SHA-256 of the DER, hex, lowercase.
    fingerprint  text NOT NULL CHECK (fingerprint ~ '^[0-9a-f]{64}$'),
    subject      text NOT NULL,
    not_after    timestamptz NOT NULL,
    -- trusted: admits devices; retiring: still admits them, shown as on its way out;
    -- blocked: devices whose chain reaches it are refused.
    state        text NOT NULL DEFAULT 'trusted' CHECK (state IN ('trusted', 'retiring', 'blocked')),
    created_by   text NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT certificate_authorities_fingerprint_key UNIQUE (project_id, fingerprint)
);

CREATE TABLE devices.enrollment_groups (
    id               uuid PRIMARY KEY,
    project_id       uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    description      text NOT NULL DEFAULT '' CHECK (char_length(description) <= 300),
    -- certificate: a chain to `ca_id`; claim_code: one of the group's codes.
    method           text NOT NULL CHECK (method IN ('certificate', 'claim_code')),
    ca_id            uuid REFERENCES devices.certificate_authorities (id) ON DELETE RESTRICT,
    -- Only hardware IDs starting with this (a factory batch's serials), when set.
    hardware_prefix  text NOT NULL DEFAULT '' CHECK (hardware_prefix ~ '^[A-Za-z0-9._-]{0,64}$'),
    -- The type devices joining it get, when they don't say.
    device_type      text CHECK (char_length(device_type) <= 40),
    -- How many devices it admits; NULL for no limit.
    slots            integer CHECK (slots IS NULL OR slots > 0),
    enabled          boolean NOT NULL DEFAULT true,
    created_by       text NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT enrollment_groups_name_key UNIQUE (project_id, name),
    CONSTRAINT enrollment_groups_ca CHECK ((method = 'certificate') = (ca_id IS NOT NULL))
);

ALTER TABLE devices.claim_codes
    ADD COLUMN group_id uuid REFERENCES devices.enrollment_groups (id) ON DELETE CASCADE;

ALTER TABLE devices.devices
    ADD COLUMN group_id          uuid REFERENCES devices.enrollment_groups (id) ON DELETE SET NULL,
    -- The certificate it claimed with: its fingerprint (hex), subject and issuer.
    ADD COLUMN cert_fingerprint  text,
    ADD COLUMN cert_subject      text,
    ADD COLUMN cert_issuer       text,
    -- The CA its chain reached, if one of the project's.
    ADD COLUMN ca_id             uuid REFERENCES devices.certificate_authorities (id) ON DELETE SET NULL,
    -- Why it's in quarantine (while pending), in words.
    ADD COLUMN quarantine_reason text,
    -- Claims made while pending, and the latest.
    ADD COLUMN attempts          integer NOT NULL DEFAULT 1,
    ADD COLUMN last_attempt_at   timestamptz;

CREATE INDEX devices_group_id_idx ON devices.devices (group_id) WHERE group_id IS NOT NULL;
CREATE INDEX claim_codes_group_id_idx ON devices.claim_codes (group_id) WHERE group_id IS NOT NULL;

-- Keys and certificates a project refuses (a rejected device's), by SHA-256 hex.
CREATE TABLE devices.blocked (
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    fingerprint  text NOT NULL CHECK (fingerprint ~ '^[0-9a-f]{64}$'),
    kind         text NOT NULL CHECK (kind IN ('key', 'certificate')),
    hardware_id  text NOT NULL,
    reason       text NOT NULL DEFAULT '' CHECK (char_length(reason) <= 300),
    blocked_by   text NOT NULL,
    blocked_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, fingerprint)
);

-- Every provisioning attempt and decision. A refusal repeated within the hour adds to `count`.
CREATE TABLE devices.provisioning_events (
    id           uuid PRIMARY KEY,
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    at           timestamptz NOT NULL DEFAULT now(),
    hardware_id  text NOT NULL,
    device_id    uuid REFERENCES devices.devices (id) ON DELETE SET NULL,
    group_id     uuid REFERENCES devices.enrollment_groups (id) ON DELETE SET NULL,
    -- enrolled: a group admitted it; quarantined: nothing did; approved / rejected: an operator
    -- decided; refused: a blocked key, certificate or CA, or a full queue.
    outcome      text NOT NULL CHECK (outcome IN ('enrolled', 'quarantined', 'approved', 'rejected', 'refused')),
    detail       text NOT NULL DEFAULT '' CHECK (char_length(detail) <= 500),
    actor        text,
    count        integer NOT NULL DEFAULT 1
);

CREATE INDEX provisioning_events_project_at_idx ON devices.provisioning_events (project_id, at DESC);

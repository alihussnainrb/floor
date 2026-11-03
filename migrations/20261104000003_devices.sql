-- Devices module (Phase 1c): device registry, claim codes and device identity.
-- Devices hold their own P-256 key; Floor stores only the public key and issues 1-hour
-- device tokens that EMQX and MediaMTX check against Floor's JWKS.

CREATE SCHEMA IF NOT EXISTS devices;

-- Codes operators create ahead of time (printed on labels). A device presenting one is
-- recognised, and approved straight away when `auto_approve` is set.
CREATE TABLE devices.claim_codes (
    id            uuid PRIMARY KEY,
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    -- SHA-256 of the normalised code (uppercase, no dashes).
    code_hash     bytea NOT NULL CONSTRAINT claim_codes_code_hash_key UNIQUE,
    -- First and last characters, so operators can tell codes apart.
    hint          text NOT NULL,
    label         text NOT NULL DEFAULT '' CHECK (char_length(label) <= 100),
    auto_approve  boolean NOT NULL DEFAULT false,
    max_uses      integer CHECK (max_uses IS NULL OR max_uses > 0),
    uses          integer NOT NULL DEFAULT 0,
    created_by    text NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz
);

CREATE INDEX claim_codes_project_id_idx ON devices.claim_codes (project_id);

CREATE TABLE devices.devices (
    id                uuid PRIMARY KEY,
    project_id        uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    -- The device's own ID, used in MQTT topics: <project>/<hardware_id>/...
    hardware_id       text NOT NULL CHECK (hardware_id ~ '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$'),
    name              text NOT NULL DEFAULT '' CHECK (char_length(name) <= 100),
    kind              text NOT NULL DEFAULT '' CHECK (char_length(kind) <= 40),
    status            text NOT NULL CHECK (status IN ('pending', 'active', 'revoked')),
    -- Uncompressed SEC1 P-256 public key (65 bytes).
    public_key        bytea NOT NULL CHECK (octet_length(public_key) = 65),
    labels            jsonb NOT NULL DEFAULT '{}'::jsonb,
    -- The code the device presented, and whether it matched a pre-registered one.
    claim_code_hint   text,
    claim_code_id     uuid REFERENCES devices.claim_codes (id) ON DELETE SET NULL,
    firmware_version  text CHECK (char_length(firmware_version) <= 64),
    created_at        timestamptz NOT NULL DEFAULT now(),
    claimed_at        timestamptz NOT NULL DEFAULT now(),
    approved_at       timestamptz,
    approved_by       text,
    revoked_at        timestamptz,
    last_token_at     timestamptz,
    token_count       bigint NOT NULL DEFAULT 0,
    CONSTRAINT devices_project_hardware_key UNIQUE (project_id, hardware_id)
);

CREATE INDEX devices_status_idx ON devices.devices (status);

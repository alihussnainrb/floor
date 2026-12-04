-- Device rules: a trigger on a telemetry field of a device type, a condition that must hold for
-- a while, how firings are grouped and cleared, and the actions to take. Written as TOML (in a
-- repo or the console) or drawn in the console's flow editor; both edit the same definition.
--
-- A rule's alerts are ordinary alerts: each rule owns a row in ops.alert_rules of kind 'device'
-- (named <project>/<rule>), so they show, are acknowledged and silenced like any other.

ALTER TABLE ops.alert_rules
    ADD COLUMN kind text NOT NULL DEFAULT 'metrics' CHECK (kind IN ('metrics', 'device')),
    ADD COLUMN project_id uuid REFERENCES core.projects (id) ON DELETE CASCADE;

CREATE SCHEMA IF NOT EXISTS rules;

CREATE TABLE rules.rules (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9-]{0,38}$'),
    enabled       boolean NOT NULL DEFAULT true,
    version       integer NOT NULL DEFAULT 1,
    definition    jsonb NOT NULL,
    source        text NOT NULL CHECK (length(source) <= 32768),
    -- Where the flow editor drew each node; the engine ignores it.
    layout        jsonb NOT NULL DEFAULT '{}',
    alert_rule_id uuid NOT NULL REFERENCES ops.alert_rules (id) ON DELETE CASCADE,
    updated_by    text NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, name)
);

CREATE TABLE rules.versions (
    rule_id    uuid NOT NULL REFERENCES rules.rules (id) ON DELETE CASCADE,
    version    integer NOT NULL,
    definition jsonb NOT NULL,
    source     text NOT NULL,
    changed_by text NOT NULL,
    changed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (rule_id, version)
);

-- Each time a rule fired for a device: when its condition started holding, when it fired, when
-- it cleared, and what each action did.
CREATE TABLE rules.firings (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    rule_id     uuid NOT NULL REFERENCES rules.rules (id) ON DELETE CASCADE,
    device_id   uuid NOT NULL,
    hardware_id text NOT NULL,
    since       timestamptz NOT NULL,
    fired_at    timestamptz NOT NULL DEFAULT now(),
    cleared_at  timestamptz,
    value       double precision,
    title       text NOT NULL DEFAULT '',
    actions     jsonb NOT NULL DEFAULT '[]'
);
CREATE UNIQUE INDEX firings_open ON rules.firings (rule_id, device_id) WHERE cleared_at IS NULL;
CREATE INDEX firings_recent ON rules.firings (rule_id, fired_at DESC);

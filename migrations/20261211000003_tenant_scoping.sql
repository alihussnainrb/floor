-- Tenant scoping for fleets sold to many organizations: each device can belong to one of its
-- project's Auth organizations, and realtime listens are filtered by it.

-- A device's organization. Set by a claim code made for that organization, by the API, or by
-- the backend (`cx.set_device_org`). An organization deleted leaves its devices unassigned.
ALTER TABLE devices.devices
    ADD COLUMN org_id uuid REFERENCES auth.orgs (id) ON DELETE SET NULL;
CREATE INDEX devices_org_id_idx ON devices.devices (project_id, org_id) WHERE org_id IS NOT NULL;

ALTER TABLE devices.claim_codes
    ADD COLUMN org_id uuid REFERENCES auth.orgs (id) ON DELETE CASCADE;

-- What a project's signed-in users (not operators or service tokens) may hear in realtime.
-- device_channels: `devices` and `mqtt:` channels for everyone (`all`), only their active
-- organization's devices (`org`), or not at all (`none`).
-- app_channels: `app:` channels the backend didn't declare are open to every signed-in user
-- (`open`) or refused (`declared`).
-- Projects that exist keep today's behaviour; new ones start closed.
ALTER TABLE core.projects
    ADD COLUMN realtime_device_channels text NOT NULL DEFAULT 'all'
        CHECK (realtime_device_channels IN ('all', 'org', 'none')),
    ADD COLUMN realtime_app_channels text NOT NULL DEFAULT 'open'
        CHECK (realtime_app_channels IN ('open', 'declared'));
ALTER TABLE core.projects
    ALTER COLUMN realtime_device_channels SET DEFAULT 'org',
    ALTER COLUMN realtime_app_channels SET DEFAULT 'declared';

-- Who may listen on each declared `app:` channel, as the project's live backend declared it
-- (`floor::channel!(…, can = "alerts:read", scope = org)`). Replaced whole each time a version
-- goes live; kept so a floord restart enforces them before the backend reconnects.
CREATE TABLE core.realtime_channels (
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name        text NOT NULL,
    roles       text[] NOT NULL DEFAULT '{}',
    permission  text,
    org_scoped  boolean NOT NULL DEFAULT false,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, name)
);

-- A backend that can't keep up loses triggers (the oldest go when 10,000 wait): say so.
INSERT INTO ops.alert_rules
    (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, builtin)
VALUES
    ('Backend dropping triggers',
     'A project''s backend fell so far behind (or was down so long) that Floor dropped triggers for it.',
     'sum by (project, kind) (increase(floor_engine_triggers_total{outcome="dropped"}[5m])) > 0', 0,
     'critical', '{{project}} dropped {{value}} {{kind}} triggers in 5 minutes', true, true, true)
ON CONFLICT (name) DO NOTHING;

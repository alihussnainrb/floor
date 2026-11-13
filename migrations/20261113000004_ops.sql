-- Ops: the audit log, platform settings, and alert rules with the alerts they raise.
CREATE SCHEMA ops;

-- Every change made through the API (not reads). Kept two years.
CREATE TABLE ops.audit (
    id         bigserial PRIMARY KEY,
    at         timestamptz NOT NULL DEFAULT now(),
    actor      text NOT NULL,
    action     text NOT NULL,
    method     text NOT NULL,
    route      text NOT NULL,
    target     text NOT NULL DEFAULT '',
    project    text,
    client     text NOT NULL DEFAULT '',
    ip         text,
    status     integer NOT NULL,
    error      text,
    request_id text
);
CREATE INDEX audit_at_idx ON ops.audit (at DESC);
CREATE INDEX audit_project_at_idx ON ops.audit (project, at DESC);
CREATE INDEX audit_actor_at_idx ON ops.audit (actor, at DESC);

-- Platform settings changed at run time, e.g. `admin_token_enabled`.
CREATE TABLE ops.settings (
    key        text PRIMARY KEY,
    value      jsonb NOT NULL,
    updated_by text NOT NULL DEFAULT '',
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE ops.alert_rules (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name           text NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 80),
    description    text NOT NULL DEFAULT '',
    -- PromQL; every series it returns is an alert.
    expr           text NOT NULL,
    for_minutes    integer NOT NULL DEFAULT 0 CHECK (for_minutes BETWEEN 0 AND 1440),
    severity       text NOT NULL CHECK (severity IN ('critical', 'warning')),
    summary        text NOT NULL DEFAULT '',
    notify_ops     boolean NOT NULL DEFAULT true,
    notify_webhook boolean NOT NULL DEFAULT false,
    enabled        boolean NOT NULL DEFAULT true,
    builtin        boolean NOT NULL DEFAULT false,
    problem        text,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE ops.alerts (
    id              uuid PRIMARY KEY,
    rule_id         uuid NOT NULL REFERENCES ops.alert_rules (id) ON DELETE CASCADE,
    -- The series' labels, canonical JSON: one alert per rule and series at a time.
    fingerprint     text NOT NULL,
    labels          jsonb NOT NULL,
    value           double precision,
    state           text NOT NULL CHECK (state IN ('pending', 'firing', 'resolved')),
    started_at      timestamptz NOT NULL,
    fired_at        timestamptz,
    resolved_at     timestamptz,
    last_seen_at    timestamptz NOT NULL,
    acknowledged_by text,
    acknowledged_at timestamptz,
    silenced_until  timestamptz
);
CREATE UNIQUE INDEX alerts_open_idx ON ops.alerts (rule_id, fingerprint) WHERE state <> 'resolved';
CREATE INDEX alerts_resolved_idx ON ops.alerts (resolved_at DESC) WHERE state = 'resolved';

INSERT INTO ops.alert_rules
    (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, builtin)
VALUES
    ('WhatsApp number disconnected',
     'A WhatsApp number lost its session; messages queue for its backups.',
     'floor_whatsapp_number_connected == 0', 5, 'critical',
     '{{label}} ({{number}}) is {{status}}', true, false, true),
    ('Device offline',
     'An approved device has not reported for 15 minutes.',
     'time() - floor_device_last_seen_timestamp_seconds > 900', 0, 'warning',
     '{{device}} in {{project}} has not reported for over 15 minutes', true, true, true),
    ('Camera bitrate low',
     'A live camera pushes under 300 kbps, usually a weak uplink.',
     'floor_camera_bitrate_kbps < 300', 10, 'warning',
     '{{camera}} in {{project}} is pushing {{value}} kbps', false, true, true),
    ('API slow',
     'The API''s 99th percentile latency is over 80 ms.',
     'histogram_quantile(0.99, sum by (le) (rate(floor_http_request_duration_seconds_bucket[5m]))) > 0.08',
     10, 'warning', 'API p99 latency is {{value}} s', true, false, true),
    ('Disk filling',
     'A disk on the server is over 80% full.',
     'max by (device) (1 - node_filesystem_avail_bytes{fstype=~"ext4|xfs|btrfs"} / node_filesystem_size_bytes{fstype=~"ext4|xfs|btrfs"}) > 0.8',
     0, 'critical', 'Disk {{device}} is {{value_pct}} full', true, false, true),
    ('Backup missed',
     'No successful base backup in 26 hours.',
     'time() - floor_backup_last_success_timestamp_seconds > 93600', 0, 'critical',
     'No successful base backup for over 26 hours', true, false, true);

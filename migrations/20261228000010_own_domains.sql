-- Customers' own domains. A project's owner names a hostname and proves it's theirs with a TXT
-- record; from then on it's among the project's hostnames (core.project_hostnames), which is
-- all that routes, certificates, deploys and sign-in go by. Until the proof is there, nothing is.
CREATE TABLE core.domains (
    project_id    uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    hostname      text NOT NULL CHECK (hostname = lower(hostname)),
    -- What its TXT record has to hold (`floor-domain=<token>`).
    token         text NOT NULL,
    -- Floor's admins put it on the project: no proof was asked for, and Floor doesn't let it go.
    vouched       boolean NOT NULL DEFAULT false,
    created_by    text NOT NULL DEFAULT '',
    created_at    timestamptz NOT NULL DEFAULT now(),
    -- Since when Floor waits for its records: added, let go, or asked about after it gave up.
    waiting_since timestamptz NOT NULL DEFAULT now(),
    -- When the proof was found; NULL while it's waited for.
    proven_at     timestamptz,
    -- Someone else proved it first, or Floor couldn't look: why the proof isn't taken.
    problem       text,
    -- What DNS answered last (floor::api::DomainCheck).
    dns           jsonb,
    -- The first time it pointed at Floor.
    connected_at  timestamptz,
    -- Since when a proven one hasn't pointed at Floor, and when its owners were told.
    away_since    timestamptz,
    warned_at     timestamptz,
    -- Floor let it go; it comes back once it points here again.
    let_go_at     timestamptz,
    checked_at    timestamptz,
    -- NULL: Floor stopped looking until someone asks.
    next_check_at timestamptz DEFAULT now(),
    PRIMARY KEY (project_id, hostname)
);
-- Any number of projects may be trying to prove a name; one has it.
CREATE UNIQUE INDEX domains_proven_idx ON core.domains (hostname) WHERE proven_at IS NOT NULL;
CREATE INDEX domains_next_check_idx ON core.domains (next_check_at);

-- Certificates asked of the certificate authority for projects' hostnames, so one team can't use
-- up the limits all of Floor shares. Kept a day.
CREATE TABLE gateway.certificate_orders (
    id       bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    org_id   uuid,
    hostname text NOT NULL,
    at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX certificate_orders_at_idx ON gateway.certificate_orders (at);

INSERT INTO ops.alert_rules
    (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, builtin)
VALUES
    ('Certificate failing',
     'Floor can''t get or renew the certificate of a project''s domain.',
     'floor_certificate_failing == 1', 30, 'critical',
     'The certificate of {{hostname}} in {{project}} can''t be renewed or issued', true, true, true),
    ('Domain not pointing at Floor',
     'A project''s own domain stopped pointing at Floor, which lets it go after 14 days.',
     'floor_domain_away == 1', 60, 'warning',
     '{{hostname}} in {{project}} doesn''t point at Floor any more', false, true, true);

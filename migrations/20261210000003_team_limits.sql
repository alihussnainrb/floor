-- What one team's apps may take of the server together (docs/deploys.md, Team limits). A team
-- without a row, or a NULL column, takes floord's `[deploys]` defaults. Floor's own team
-- (`floor`) has no limits.
CREATE TABLE deploys.team_limits (
    org_id     uuid PRIMARY KEY REFERENCES identity.orgs (id) ON DELETE CASCADE,
    apps       integer CHECK (apps BETWEEN 0 AND 1000),
    memory_mb  integer CHECK (memory_mb BETWEEN 0 AND 1048576),
    cpu        double precision CHECK (cpu BETWEEN 0 AND 1024),
    updated_at timestamptz NOT NULL DEFAULT now()
);

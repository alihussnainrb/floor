-- What each release's code says about who may do what (docs/auth.md), so a deploy can show what it
-- changes, and what organization roles may do can come from the code.
CREATE TABLE deploys.permissions (
    deployment_id uuid PRIMARY KEY REFERENCES deploys.deployments (id) ON DELETE CASCADE,
    -- {"gates:open": {"roles": ["admin"], "limited": {"user": ["own"]}, "org_roles": ["guard"]}}
    grants        jsonb NOT NULL,
    -- [{"what": "POST /api/gates/{lane}/open", "can": "gates:open"}]
    checks        jsonb NOT NULL,
    -- permissions.rs or permissions.ts.
    file          text NOT NULL,
    -- {"gates:open": ["guard"]}; NULL when the code names no organization role.
    org_roles     jsonb,
    -- What going live changed (or would, for a preview).
    changes       jsonb
);

-- The release that made a change, when it wasn't a person. No foreign key: the change stays when
-- the deployment's row goes.
ALTER TABLE auth.role_changes ADD COLUMN release jsonb;

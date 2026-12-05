-- Early access: people ask for an account from the landing page and Floor's staff approve
-- them. An approved person gets a one-time link to onboarding, where they name their team
-- (an organization) and make its first project. Customers see only their team's projects;
-- staff (operators) see everything.

-- Who may get a Floor account: nobody new (closed), people staff approve (early_access), or
-- anyone straight away (open). One row.
CREATE TABLE identity.signup_settings (
    id          boolean PRIMARY KEY DEFAULT true CHECK (id),
    mode        text NOT NULL DEFAULT 'early_access'
                CHECK (mode IN ('closed', 'early_access', 'open')),
    updated_by  text NOT NULL DEFAULT 'migration',
    updated_at  timestamptz NOT NULL DEFAULT now()
);
INSERT INTO identity.signup_settings (id) VALUES (true);

CREATE TABLE identity.access_requests (
    id          uuid PRIMARY KEY,
    -- Stored lowercased. Asking again with the same email updates a waiting request.
    email       text NOT NULL CONSTRAINT access_requests_email_key UNIQUE
                CHECK (email = lower(email) AND position('@' IN email) > 1),
    name        text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    company     text NOT NULL DEFAULT '' CHECK (char_length(company) <= 100),
    -- Devices in the first year.
    devices     text NOT NULL DEFAULT 'unknown'
                CHECK (devices IN ('unknown', 'under_100', '100_500', '500_2000', 'over_2000')),
    building    text NOT NULL CHECK (char_length(building) BETWEEN 1 AND 2000),
    heard       text NOT NULL DEFAULT '' CHECK (char_length(heard) <= 200),
    status      text NOT NULL DEFAULT 'waiting'
                CHECK (status IN ('waiting', 'approved', 'declined')),
    -- The line staff added to the approval email.
    note        text NOT NULL DEFAULT '' CHECK (char_length(note) <= 1000),
    decided_by  text,
    decided_at  timestamptz,
    -- The account an approval made.
    user_id     uuid REFERENCES identity.users (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX access_requests_status_idx ON identity.access_requests (status, created_at DESC);

-- Customers use the console too, for their own team only. `team_role` is their role in their
-- organization (`org_id`); none until onboarding makes the team.
ALTER TABLE identity.users
    ADD COLUMN customer  boolean NOT NULL DEFAULT false,
    ADD COLUMN team_role text CHECK (team_role IN ('owner', 'developer'));

ALTER TABLE identity.orgs
    ADD COLUMN status     text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended')),
    ADD COLUMN created_by text NOT NULL DEFAULT '',
    ADD COLUMN request_id uuid REFERENCES identity.access_requests (id) ON DELETE SET NULL;

-- The team a project belongs to. Every project there is now belongs to Floor's own.
ALTER TABLE core.projects
    ADD COLUMN org_id uuid CONSTRAINT projects_org_id_fkey
        REFERENCES identity.orgs (id) ON DELETE RESTRICT;
UPDATE core.projects
   SET org_id = (SELECT id FROM identity.orgs WHERE slug = 'floor'
                 UNION ALL
                 SELECT id FROM identity.orgs WHERE id = '01930000-0000-7000-8000-000000000001'
                 LIMIT 1);
CREATE INDEX projects_org_id_idx ON core.projects (org_id);

-- The one-time link from the approval email (7 days).
ALTER TABLE identity.links DROP CONSTRAINT links_kind_check;
ALTER TABLE identity.links ADD CONSTRAINT links_kind_check
    CHECK (kind IN ('invite', 'reset', 'sign_in', 'onboard'));

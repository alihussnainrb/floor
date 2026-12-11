-- Auth organizations (docs/auth.md): people belong to many organizations, with a role in each;
-- the project defines the roles and the permissions they carry. Like Clerk's organizations.

-- How organizations work in a project: AuthOrgSettings as JSON (on, noun, allow_create,
-- max_created, max_members, creator_role, default_role, required, domains).
ALTER TABLE auth.settings ADD COLUMN orgs jsonb NOT NULL DEFAULT '{}';

-- Public metadata the app reads, private metadata only the backend and the console see, and
-- unsafe metadata the person writes themselves.
ALTER TABLE auth.users
    ADD COLUMN public_metadata  jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN private_metadata jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN unsafe_metadata  jsonb NOT NULL DEFAULT '{}';

-- The roles members hold. Every project starts with admin and member (made the first time it
-- asks for its roles); after that they're the project's to change.
CREATE TABLE auth.roles (
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    key          text NOT NULL CHECK (key ~ '^[a-z][a-z0-9_-]{0,31}$'),
    name         text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    description  text NOT NULL DEFAULT '' CHECK (char_length(description) <= 300),
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, key)
);

-- Permissions: `feature:action` the project defines, and Floor's own `sys:…` (system), which
-- Floor's organization API checks.
CREATE TABLE auth.permissions (
    project_id   uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    key          text NOT NULL
                 CHECK (key ~ '^(sys:)?[a-z][a-z0-9_-]{0,31}:[a-z][a-z0-9_-]{0,31}$'),
    name         text NOT NULL DEFAULT '' CHECK (char_length(name) <= 60),
    description  text NOT NULL DEFAULT '' CHECK (char_length(description) <= 300),
    system       boolean NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, key),
    CONSTRAINT permissions_system_prefix CHECK (system = (key LIKE 'sys:%'))
);

CREATE TABLE auth.role_permissions (
    project_id  uuid NOT NULL,
    role        text NOT NULL,
    permission  text NOT NULL,
    PRIMARY KEY (project_id, role, permission),
    FOREIGN KEY (project_id, role) REFERENCES auth.roles (project_id, key) ON DELETE CASCADE,
    FOREIGN KEY (project_id, permission)
        REFERENCES auth.permissions (project_id, key) ON DELETE CASCADE
);

CREATE TABLE auth.orgs (
    id                uuid PRIMARY KEY,
    project_id        uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    slug              text NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    name              text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    image_url         text CHECK (char_length(image_url) <= 500),
    public_metadata   jsonb NOT NULL DEFAULT '{}',
    private_metadata  jsonb NOT NULL DEFAULT '{}',
    max_members       integer CHECK (max_members IS NULL OR max_members >= 1),
    created_by        uuid REFERENCES auth.users (id) ON DELETE SET NULL,
    -- app, backend, an operator, or 'moved' (from the old one-org-per-user column).
    created_via       text NOT NULL DEFAULT '',
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT orgs_project_slug_key UNIQUE (project_id, slug)
);

CREATE INDEX orgs_project_created_idx ON auth.orgs (project_id, created_at DESC);

-- A person in an organization, with one role there. A role can't be deleted while members
-- hold it.
CREATE TABLE auth.memberships (
    org_id            uuid NOT NULL REFERENCES auth.orgs (id) ON DELETE CASCADE,
    user_id           uuid NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
    project_id        uuid NOT NULL,
    role              text NOT NULL,
    public_metadata   jsonb NOT NULL DEFAULT '{}',
    private_metadata  jsonb NOT NULL DEFAULT '{}',
    -- created, invited, domain, added, moved.
    joined_by         text NOT NULL DEFAULT 'added',
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, user_id),
    FOREIGN KEY (project_id, role) REFERENCES auth.roles (project_id, key)
);

CREATE INDEX memberships_user_idx ON auth.memberships (user_id);
CREATE INDEX memberships_role_idx ON auth.memberships (project_id, role);

-- Invitations by email. Only a SHA-256 of the link's token is stored.
CREATE TABLE auth.org_invitations (
    id           uuid PRIMARY KEY,
    project_id   uuid NOT NULL,
    org_id       uuid NOT NULL REFERENCES auth.orgs (id) ON DELETE CASCADE,
    email        text NOT NULL CHECK (email = lower(email) AND position('@' IN email) > 1),
    role         text NOT NULL,
    status       text NOT NULL DEFAULT 'pending'
                 CHECK (status IN ('pending', 'accepted', 'revoked')),
    token_hash   bytea CONSTRAINT org_invitations_token_hash_key UNIQUE,
    invited_by   text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    accepted_at  timestamptz,
    accepted_by  uuid REFERENCES auth.users (id) ON DELETE SET NULL,
    FOREIGN KEY (project_id, role) REFERENCES auth.roles (project_id, key) ON DELETE CASCADE
);

CREATE UNIQUE INDEX org_invitations_pending_key
    ON auth.org_invitations (org_id, email) WHERE status = 'pending';
CREATE INDEX org_invitations_email_idx
    ON auth.org_invitations (project_id, email) WHERE status = 'pending';

-- An organization's email domains. A domain belongs to one organization in a project.
CREATE TABLE auth.org_domains (
    id           uuid PRIMARY KEY,
    project_id   uuid NOT NULL,
    org_id       uuid NOT NULL REFERENCES auth.orgs (id) ON DELETE CASCADE,
    domain       text NOT NULL CHECK (domain = lower(domain) AND domain LIKE '%.%'),
    enrollment   text NOT NULL DEFAULT 'manual' CHECK (enrollment IN ('manual', 'auto_invite')),
    verified_at  timestamptz,
    verified_by  text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT org_domains_org_domain_key UNIQUE (org_id, domain)
);
-- Any organization may claim a domain; only one may have it verified (so a claim can't block
-- the organization that really owns it).
CREATE UNIQUE INDEX org_domains_verified_key ON auth.org_domains (project_id, domain)
    WHERE verified_at IS NOT NULL;

-- The session's active organization, and the one a person used last (a new sign-in returns
-- to it).
ALTER TABLE auth.sessions ADD COLUMN org_id uuid REFERENCES auth.orgs (id) ON DELETE SET NULL;
ALTER TABLE auth.users ADD COLUMN last_org_id uuid REFERENCES auth.orgs (id) ON DELETE SET NULL;

-- Codes that prove an address at an organization's domain.
ALTER TABLE auth.challenges DROP CONSTRAINT challenges_purpose_check;
ALTER TABLE auth.challenges ADD CONSTRAINT challenges_purpose_check
    CHECK (purpose IN ('sign_in', 'confirm', 'reset', 'invite', 'domain'));

-- Moving over: each project's `auth.users.org` slugs become its organizations, their people
-- members with the default role, and organizations are turned on there.
WITH projects AS (SELECT DISTINCT project_id FROM auth.users WHERE org IS NOT NULL)
INSERT INTO auth.roles (project_id, key, name, description)
SELECT p.project_id, r.key, r.name, r.description
  FROM projects p
 CROSS JOIN (VALUES ('admin', 'Admin', 'Everything, including deleting the organization'),
                    ('member', 'Member', 'Sees the organization and its people')) AS r (key, name, description)
ON CONFLICT DO NOTHING;

WITH projects AS (SELECT DISTINCT project_id FROM auth.users WHERE org IS NOT NULL)
INSERT INTO auth.permissions (project_id, key, name, system)
SELECT p.project_id, s.key, s.name, true
  FROM projects p
 CROSS JOIN (VALUES ('sys:profile:manage', 'Manage the organization'),
                    ('sys:profile:delete', 'Delete the organization'),
                    ('sys:members:read', 'See members'),
                    ('sys:members:manage', 'Manage members and invitations'),
                    ('sys:domains:read', 'See domains'),
                    ('sys:domains:manage', 'Manage domains')) AS s (key, name)
ON CONFLICT DO NOTHING;

INSERT INTO auth.role_permissions (project_id, role, permission)
SELECT p.project_id, 'admin', p.key FROM auth.permissions p WHERE p.system
UNION ALL
SELECT p.project_id, 'member', p.key FROM auth.permissions p WHERE p.key = 'sys:members:read'
ON CONFLICT DO NOTHING;

INSERT INTO auth.orgs (id, project_id, slug, name, created_via)
SELECT gen_random_uuid(), project_id, org, org, 'moved'
  FROM (SELECT DISTINCT project_id, org FROM auth.users WHERE org IS NOT NULL) o
ON CONFLICT DO NOTHING;

INSERT INTO auth.memberships (org_id, user_id, project_id, role, joined_by, created_at)
SELECT o.id, u.id, u.project_id, 'member', 'moved', u.created_at
  FROM auth.users u
  JOIN auth.orgs o ON o.project_id = u.project_id AND o.slug = u.org
ON CONFLICT DO NOTHING;

UPDATE auth.users u SET last_org_id = o.id
  FROM auth.orgs o WHERE o.project_id = u.project_id AND o.slug = u.org;

INSERT INTO auth.settings (project_id, orgs, updated_by)
SELECT DISTINCT project_id, '{"on": true}'::jsonb, 'organizations moved over'
  FROM auth.users WHERE org IS NOT NULL
ON CONFLICT (project_id) DO UPDATE SET orgs = auth.settings.orgs || '{"on": true}'::jsonb;

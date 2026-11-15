-- Environments: a project's staging (or qa, …) is a project of its own under it, so it has its
-- own database, devices, files, queues and secrets. The project itself is its production.
ALTER TABLE core.projects
    ADD COLUMN parent_id uuid REFERENCES core.projects (id) ON DELETE RESTRICT,
    ADD COLUMN environment text NOT NULL DEFAULT 'production'
        CHECK (environment ~ '^[a-z][a-z0-9-]{0,19}$'),
    ADD CONSTRAINT projects_environment_parent
        CHECK ((parent_id IS NULL) = (environment = 'production'));

CREATE UNIQUE INDEX projects_parent_environment
    ON core.projects (parent_id, environment) WHERE parent_id IS NOT NULL;

-- One repository deploys each of its branches to one environment: main to production,
-- staging to staging. A repository was linked to one project only.
ALTER TABLE deploys.repos DROP CONSTRAINT repos_repository_key;
ALTER TABLE deploys.repos ADD CONSTRAINT repos_repository_branch_key
    UNIQUE (repository, production_branch);

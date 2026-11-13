-- Deploys: what a project's repos deploy (sites, apps, workers), each deployment with its log,
-- which one serves each environment, per-environment variables, and the repos linked to a
-- project (their CI may trade a GitHub OIDC token for a deploy token).
CREATE SCHEMA deploys;

CREATE TABLE deploys.repos (
    project_id        uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    -- `owner/name`, lower case.
    repository        text NOT NULL UNIQUE CHECK (repository = lower(repository)),
    production_branch text NOT NULL DEFAULT 'main',
    created_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, repository)
);

CREATE TABLE deploys.targets (
    id         uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name       text NOT NULL CHECK (name ~ '^[a-z][a-z0-9-]{0,39}$'),
    kind       text NOT NULL CHECK (kind IN ('site', 'app', 'worker')),
    -- Production hostname; one of the project's.
    hostname   text,
    -- spa, port, health_path, memory_mb.
    settings   jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, name)
);

CREATE TABLE deploys.deployments (
    id          uuid PRIMARY KEY,
    target_id   uuid NOT NULL REFERENCES deploys.targets (id) ON DELETE CASCADE,
    environment text NOT NULL CHECK (environment IN ('production', 'preview')),
    pr          integer CHECK (pr > 0),
    branch      text NOT NULL DEFAULT '',
    commit_sha  text NOT NULL DEFAULT '',
    message     text NOT NULL DEFAULT '',
    author      text NOT NULL DEFAULT '',
    ci_url      text,
    status      text NOT NULL CHECK (status IN ('pending', 'deploying', 'ready', 'failed', 'removed')),
    error       text,
    url         text,
    artifact    jsonb NOT NULL DEFAULT '{}',
    created_by  text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    ready_at    timestamptz,
    CHECK ((environment = 'preview') = (pr IS NOT NULL))
);
CREATE INDEX deployments_target_idx ON deploys.deployments (target_id, created_at DESC);

-- Which deployment serves each environment of a target; a preview per pull request (pr 0 is
-- production).
CREATE TABLE deploys.active (
    target_id     uuid NOT NULL REFERENCES deploys.targets (id) ON DELETE CASCADE,
    environment   text NOT NULL,
    pr            integer NOT NULL DEFAULT 0,
    deployment_id uuid NOT NULL REFERENCES deploys.deployments (id) ON DELETE CASCADE,
    -- The gateway route serving it.
    route_id      uuid,
    hostname      text NOT NULL,
    since         timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (target_id, environment, pr)
);

CREATE TABLE deploys.events (
    id            bigserial PRIMARY KEY,
    deployment_id uuid NOT NULL REFERENCES deploys.deployments (id) ON DELETE CASCADE,
    at            timestamptz NOT NULL DEFAULT now(),
    level         text NOT NULL DEFAULT 'info',
    message       text NOT NULL
);
CREATE INDEX events_deployment_idx ON deploys.events (deployment_id, id);

-- Values sealed under the master key like core secrets; secret ones are never shown again.
CREATE TABLE deploys.variables (
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    environment text NOT NULL CHECK (environment IN ('production', 'preview', 'all')),
    name        text NOT NULL CHECK (name ~ '^[A-Z_][A-Z0-9_]{0,63}$'),
    sealed      bytea NOT NULL,
    key_id      smallint NOT NULL,
    secret      boolean NOT NULL DEFAULT false,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, environment, name)
);

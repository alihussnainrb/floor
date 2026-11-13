-- The Floor GitHub App: which installation can reach each linked repo, and what Floor posted
-- there for each deployment (a check run, a GitHub deployment) and each pull request (one
-- comment with every preview's link, edited as they change).
ALTER TABLE deploys.repos ADD COLUMN installation_id bigint;

-- The repo whose CI made a deployment (deploy tokens name it); feedback goes there.
ALTER TABLE deploys.deployments ADD COLUMN repository text;
ALTER TABLE deploys.deployments ADD COLUMN check_run_id bigint;
ALTER TABLE deploys.deployments ADD COLUMN github_deployment_id bigint;

CREATE TABLE deploys.pr_comments (
    repository text NOT NULL,
    pr         integer NOT NULL,
    comment_id bigint NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (repository, pr)
);

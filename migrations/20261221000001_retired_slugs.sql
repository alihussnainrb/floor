-- The slugs of deleted projects, and the team each belonged to. Files, retained MQTT messages,
-- logs and backends' link tokens go by a project's slug, so another team that took the slug would
-- find them. Only the team that had it may use it again.
CREATE TABLE core.retired_slugs (
    slug       text PRIMARY KEY,
    -- No foreign key: a slug stays retired when its team is deleted too.
    org_id     uuid,
    retired_at timestamptz NOT NULL DEFAULT now()
);

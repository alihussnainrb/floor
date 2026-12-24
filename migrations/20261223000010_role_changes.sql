-- What each change to an organization role's permissions gave and took, so the console can show it
-- and undo it (docs/auth.md). A role without its permission can lock people out, and nothing else
-- keeps what it had before.
CREATE TABLE auth.role_changes (
    id          uuid PRIMARY KEY,
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    at          timestamptz NOT NULL DEFAULT now(),
    actor       text NOT NULL,
    -- [{"role": "guard", "gained": [], "lost": ["gates:open"], "people": 8}]
    roles       jsonb NOT NULL,
    -- The permission this deleted (or an undo brought back), with its name and description.
    permission  jsonb,
    undo_of     uuid REFERENCES auth.role_changes (id) ON DELETE CASCADE,
    undone_at   timestamptz
);
CREATE INDEX role_changes_project_idx ON auth.role_changes (project_id, at DESC);

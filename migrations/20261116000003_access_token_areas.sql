-- Access tokens with a reach: the areas of Floor a token may use, each read or write, and the
-- projects it may touch. NULL areas: every area, at the token's `scope` (what tokens did
-- before). NULL projects: every project.
ALTER TABLE identity.access_tokens
    ADD COLUMN areas jsonb CHECK (areas IS NULL OR (jsonb_typeof(areas) = 'object' AND areas <> '{}'::jsonb)),
    ADD COLUMN projects text[] CHECK (projects IS NULL OR cardinality(projects) > 0);

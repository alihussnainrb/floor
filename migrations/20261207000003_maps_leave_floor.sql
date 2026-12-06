-- Maps left floord (2026-12-07), and tokens no longer have a "maps" area. A token that reached
-- only maps can do nothing now, and an empty list of areas isn't allowed: it goes. A token
-- with other areas keeps those.
DELETE FROM identity.access_tokens WHERE areas IS NOT NULL AND areas - 'maps' = '{}'::jsonb;
UPDATE identity.access_tokens SET areas = areas - 'maps' WHERE areas ? 'maps';

-- The organization seeded for the people who run Floor is Floor's own, not a customer's: the
-- seed row (its id from 20261104000001_identity.sql) becomes `floor` / "Floor". Its members,
-- roles and history stay; an org someone already named `floor` is left alone.
UPDATE identity.orgs
SET slug = 'floor', name = 'Floor', updated_at = now()
WHERE id = '01930000-0000-7000-8000-000000000001'
  AND slug = 'inlights'
  AND NOT EXISTS (SELECT 1 FROM identity.orgs WHERE slug = 'floor');

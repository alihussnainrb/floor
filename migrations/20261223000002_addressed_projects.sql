-- Floor answers more than devices at a project's own address (`gate.example.com`): the project's
-- users sign in and follow live updates there too. So a project set up for sign-in needs a
-- certificate there as well, even when nothing is deployed.
--
-- Set up means it has users, or someone in its team has looked up its publishable key. Still not
-- every project: Let's Encrypt limits how many new certificates a domain gets in a week.
CREATE VIEW core.addressed_projects AS
    SELECT p.id, p.slug
      FROM core.projects p
     WHERE EXISTS (SELECT 1 FROM devices.projects d WHERE d.id = p.id)
        OR EXISTS (SELECT 1 FROM auth.publishable_keys k WHERE k.project_id = p.id)
        OR EXISTS (SELECT 1 FROM auth.users u WHERE u.project_id = p.id);

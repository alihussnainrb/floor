-- The people who had a role in a project through Floor's own sign-in become that project's Auth
-- users (docs/auth.md), keeping their email, name, organization, role, status and password.
-- Someone with roles in several projects becomes a user of each. Their Floor account stays as it
-- was (an operator still signs in to the console); only projects' sign-in moves.

-- Projects that had people sign in with email and password: they keep doing so.
INSERT INTO auth.settings (project_id, methods, updated_by)
SELECT DISTINCT ur.project_id,
       '{"email_password": {"on": true, "confirm_email": true, "min_length": 10}}'::jsonb,
       'moved from Floor sign-in'
  FROM identity.user_roles ur
ON CONFLICT (project_id) DO NOTHING;

-- A user keeps their Floor id in the first of their projects (by slug), so the `sub` a backend
-- stored for them still names them there; elsewhere they get a new one.
INSERT INTO auth.users (id, project_id, email, name, org, role, status, password_hash,
                        email_confirmed_at, created_by, created_at, last_sign_in_at)
SELECT CASE WHEN row_number() OVER (PARTITION BY u.id ORDER BY p.slug) = 1
            THEN u.id ELSE gen_random_uuid() END,
       ur.project_id,
       u.email,
       u.name,
       o.slug,
       ur.role,
       u.status,
       u.password_hash,
       CASE WHEN u.password_hash IS NOT NULL THEN ur.granted_at END,
       'moved from Floor sign-in',
       ur.granted_at,
       u.last_sign_in_at
  FROM identity.user_roles ur
  JOIN identity.users u ON u.id = ur.user_id
  JOIN core.projects p ON p.id = ur.project_id
  LEFT JOIN identity.orgs o ON o.id = u.org_id
ON CONFLICT DO NOTHING;

-- Their links (invites, resets) go back to the project's own hostnames until an operator says
-- otherwise in the console (Auth › Keys and URLs).
INSERT INTO auth.redirect_urls (project_id, url, note)
SELECT h.project_id, 'https://' || h.hostname || '/*', 'the project''s hostname'
  FROM core.project_hostnames h
 WHERE h.hostname NOT LIKE '%*%'
   AND h.project_id IN (SELECT project_id FROM identity.user_roles)
ON CONFLICT DO NOTHING;

-- Super users now sign in to the admin panel with accounts of their own (20261219000001).
-- From this release a console session or access token of an operator's account is that of a
-- customer in Floor's own team, so the ones made before are ended: everyone signs in again once.
DELETE FROM identity.sessions s
 USING identity.users u
 WHERE u.id = s.user_id AND u.operator AND s.kind = 'console';

UPDATE identity.access_tokens t
   SET revoked_at = now()
  FROM identity.users u
 WHERE u.id = t.user_id AND u.operator AND t.revoked_at IS NULL;

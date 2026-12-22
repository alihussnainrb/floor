-- A conversation with Ask Floor belongs to a console account or a super user (20261219000001):
-- its owner is one of either's ids, so it can't point at `identity.users` only.
ALTER TABLE assistant.conversations DROP CONSTRAINT conversations_user_id_fkey;

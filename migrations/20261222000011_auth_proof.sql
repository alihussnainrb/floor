-- A phone number typed beside an email at sign-up is only what that person says. Until a code
-- proves it, it's a claim: it signs nobody in, and it doesn't keep the number's owner from
-- having an account. So only numbers an account holds are unique in a project. Which those are is
-- also in crates/auth/src/users.rs (HOLDS_PHONE).
DROP INDEX auth.users_project_phone_key;
CREATE UNIQUE INDEX users_project_phone_key ON auth.users (project_id, phone)
    WHERE phone IS NOT NULL
      AND (phone_confirmed_at IS NOT NULL OR email IS NULL OR created_by <> 'sign-up');

-- What a backend gave to an email address whose account hasn't confirmed it yet: anyone can sign
-- up with someone else's address. It becomes theirs with the first proof of the address.
ALTER TABLE auth.users
    ADD COLUMN granted_role text,
    ADD COLUMN granted_org  text;

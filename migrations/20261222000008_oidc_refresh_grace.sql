-- "Sign in with Floor" gets the few seconds a project's own sign-in has (…07_refresh_grace): a
-- product that refreshes twice at the same moment, or loses the answer and asks again, gets the
-- same next token instead of signing its user out. Kept sealed under the master key, since only
-- a token's hash is stored otherwise.
ALTER TABLE identity.refresh_tokens
    ADD COLUMN next_sealed  bytea,
    ADD COLUMN next_key_id  smallint;

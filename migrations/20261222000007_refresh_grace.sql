-- A refresh token stops working once it's used, and using it again ends the session: a copy is
-- out there. But two tabs refresh at the same moment, and a phone loses the answer and asks
-- again. So for a few seconds the token before the current one is answered with the current one
-- instead (kept sealed under the master key, since only its hash is stored otherwise).
ALTER TABLE auth.sessions
    ADD COLUMN rotated_at      timestamptz,
    ADD COLUMN refresh_sealed  bytea,
    ADD COLUMN refresh_key_id  smallint;

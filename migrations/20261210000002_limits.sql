-- The sign-in and request throttles, in Postgres: they survive a restart, and the admin panel
-- can see and reset them (Admin > Server > Rate limits).

CREATE TABLE identity.limits (
    key          text PRIMARY KEY,
    count        integer NOT NULL,
    forgiven     integer NOT NULL DEFAULT 0,
    window_start timestamptz NOT NULL
);

-- Old windows are pruned by the admin list; this finds them.
CREATE INDEX limits_window_start ON identity.limits (window_start);

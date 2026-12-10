-- Feature requests: anyone can ask from the landing page's form; Floor's super admins
-- triage them in the admin panel (status and a note).

CREATE TABLE ops.feature_requests (
    id         uuid PRIMARY KEY,
    title      text NOT NULL,
    detail     text NOT NULL DEFAULT '',
    email      text NOT NULL,
    name       text NOT NULL DEFAULT '',
    status     text NOT NULL DEFAULT 'new'
               CHECK (status IN ('new', 'planned', 'done', 'declined')),
    note       text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- The admin panel lists by status, newest first.
CREATE INDEX feature_requests_status ON ops.feature_requests (status, created_at DESC);

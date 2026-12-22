-- What a deleted project leaves outside Postgres: its running apps and their folders, files in
-- blob storage, uploads that were never finished, retained MQTT messages. floord clears them
-- after the project is deleted, and marks the slug as cleaned.
ALTER TABLE core.retired_slugs
    -- What can't be found by the slug once the project's rows are gone: its deployments' ids and
    -- its unfinished uploads ({"apps": [id], "uploads": [[upload_id, key]]}).
    ADD COLUMN leftovers      jsonb NOT NULL DEFAULT '{}',
    -- Until then the slug can't be used again, not by its own team either.
    ADD COLUMN cleaned_at     timestamptz,
    -- Once more at this time: an upload link signed before the deletion works until it expires.
    ADD COLUMN clean_again_at timestamptz;

-- Those deleted before this stay as they are: Floor said then that a project's files stay.
UPDATE core.retired_slugs SET cleaned_at = now();

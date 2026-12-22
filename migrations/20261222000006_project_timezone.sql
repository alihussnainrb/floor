-- A project's time zone (IANA): what 02:00 in its schedules and "today" in its counts mean.
-- Until now every project's was Asia/Karachi, so the ones that exist keep it; new ones start
-- on UTC until somebody picks theirs (the console takes the browser's).
ALTER TABLE core.projects ADD COLUMN timezone text NOT NULL DEFAULT 'Asia/Karachi';
ALTER TABLE core.projects ALTER COLUMN timezone SET DEFAULT 'UTC';

-- True: the entry names no zone of its own and is read in the project's. `timezone` is then the
-- zone `next_run_at` was worked out in, so a change of the project's shows.
ALTER TABLE jobs.cron ADD COLUMN follows_project boolean NOT NULL DEFAULT false;

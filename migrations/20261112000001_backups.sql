-- Data module (Phase 2d): results of restore drills (deploy/backup/restore-drill.sh), shown next
-- to backup status. Backups themselves live in the pgBackRest repository.

CREATE TABLE data.restore_drills (
    id             uuid PRIMARY KEY,
    at             timestamptz NOT NULL DEFAULT now(),
    ok             boolean NOT NULL,
    duration_secs  bigint NOT NULL CHECK (duration_secs >= 0),
    backup_label   text CHECK (char_length(backup_label) <= 100),
    target         text NOT NULL CHECK (char_length(target) <= 100),
    notes          text CHECK (char_length(notes) <= 2000),
    recorded_by    text NOT NULL
);

CREATE INDEX restore_drills_at_idx ON data.restore_drills (at DESC);

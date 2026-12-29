-- Data module: how the copy of the projects' files stands (docs/backups.md, crates/data/src/
-- files_backup.rs). One row, made by the first pass.
CREATE TABLE data.files_backup (
    one         boolean PRIMARY KEY DEFAULT true CHECK (one),
    -- When the last pass that copied everything began: every file from before then has a copy.
    complete_at timestamptz,
    files       bigint,
    bytes       bigint,
    -- Why the last pass didn't finish.
    error       text,
    -- Since when most of the files have been gone, while their copies are kept.
    held_since  timestamptz
);

-- A pass runs every hour, so this is two in a row.
INSERT INTO ops.alert_rules
    (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, builtin)
VALUES
    ('Files not backed up',
     'The copy of the projects'' files off the server has failed for over two hours, or a day passed without one.',
     'floor_files_backup_failing == 1', 130, 'critical',
     'The projects'' files aren''t being copied off the server', true, false, true);

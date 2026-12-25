-- Ops module: an alert when Postgres can't ship its change log (WAL) to the backups. A key that
-- stopped working would otherwise show only as a missed backup, up to 26 hours later, while the
-- unshipped segments fill the disk (docs/backups.md).

INSERT INTO ops.alert_rules
    (name, description, expr, for_minutes, severity, summary, notify_ops, notify_webhook, builtin)
VALUES
    ('Backups not shipping',
     'Postgres can''t send its change log to the backups; it keeps it on its own disk until it can.',
     'floor_backup_wal_failing == 1', 10, 'critical',
     'The change log (WAL) hasn''t reached the backups for over 10 minutes', true, false, true);

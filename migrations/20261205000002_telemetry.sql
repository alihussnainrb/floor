-- Typed telemetry: every numeric field a device's type declares, one row per reading.
--
-- Raw readings are range-partitioned by day; floord creates partitions a few days ahead and
-- drops whole days once every project's raw retention has passed them (shorter retentions are
-- deleted at the nightly compaction). 5-minute and hourly rollups keep count, sum, min and max
-- per device and field; floord recomputes the buckets that got data, so late readings and
-- repeats stay right. `latest` holds each device's newest value per field.

CREATE SCHEMA IF NOT EXISTS telemetry;

CREATE TABLE telemetry.points (
    project_id  uuid NOT NULL,
    device_id   uuid NOT NULL,
    field       text NOT NULL,
    ts          timestamptz NOT NULL,
    value       double precision NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now()
) PARTITION BY RANGE (ts);
CREATE UNIQUE INDEX points_key ON telemetry.points (device_id, field, ts);
CREATE INDEX points_project ON telemetry.points (project_id, field, ts);

CREATE TABLE telemetry.latest (
    project_id uuid NOT NULL,
    device_id  uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    field      text NOT NULL,
    ts         timestamptz NOT NULL,
    value      double precision NOT NULL,
    PRIMARY KEY (device_id, field)
);
CREATE INDEX latest_project ON telemetry.latest (project_id, field);

CREATE TABLE telemetry.rollup_5m (
    project_id uuid NOT NULL,
    device_id  uuid NOT NULL,
    field      text NOT NULL,
    bucket     timestamptz NOT NULL,
    n          integer NOT NULL,
    sum        double precision NOT NULL,
    min        double precision NOT NULL,
    max        double precision NOT NULL,
    PRIMARY KEY (device_id, field, bucket)
);
CREATE INDEX rollup_5m_project ON telemetry.rollup_5m (project_id, field, bucket);

CREATE TABLE telemetry.rollup_1h (LIKE telemetry.rollup_5m INCLUDING ALL);

-- How long each tier is kept, per project. NULL hourly_days keeps hourly rollups forever.
CREATE TABLE telemetry.retention (
    project_id  uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    raw_days    integer NOT NULL DEFAULT 30 CHECK (raw_days BETWEEN 1 AND 90),
    rollup_days integer NOT NULL DEFAULT 365 CHECK (rollup_days BETWEEN 7 AND 1830),
    hourly_days integer CHECK (hourly_days BETWEEN 30 AND 36500),
    updated_by  text NOT NULL DEFAULT '',
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Daily partitions from `back` days ago to `ahead` days on (UTC days). Returns how many it made.
CREATE FUNCTION telemetry.ensure_partitions(back integer, ahead integer) RETURNS integer
LANGUAGE plpgsql AS $$
DECLARE
    d date;
    made integer := 0;
    name text;
BEGIN
    FOR d IN SELECT generate_series((now() AT TIME ZONE 'UTC')::date - back,
                                    (now() AT TIME ZONE 'UTC')::date + ahead,
                                    interval '1 day')::date LOOP
        name := 'points_' || to_char(d, 'YYYYMMDD');
        IF to_regclass('telemetry.' || name) IS NULL THEN
            EXECUTE format(
                'CREATE TABLE telemetry.%I PARTITION OF telemetry.points FOR VALUES FROM (%L) TO (%L)',
                name, (d::timestamp AT TIME ZONE 'UTC'), ((d + 1)::timestamp AT TIME ZONE 'UTC'));
            made := made + 1;
        END IF;
    END LOOP;
    RETURN made;
END $$;

-- Drop the daily partitions wholly before `cutoff`. Returns how many it dropped.
CREATE FUNCTION telemetry.drop_partitions_before(cutoff date) RETURNS integer
LANGUAGE plpgsql AS $$
DECLARE
    part record;
    dropped integer := 0;
BEGIN
    FOR part IN
        SELECT c.relname FROM pg_inherits i
        JOIN pg_class c ON c.oid = i.inhrelid
        JOIN pg_class p ON p.oid = i.inhparent
        JOIN pg_namespace n ON n.oid = p.relnamespace
        WHERE n.nspname = 'telemetry' AND p.relname = 'points'
          AND c.relname ~ '^points_[0-9]{8}$'
          AND to_date(substr(c.relname, 8), 'YYYYMMDD') < cutoff
    LOOP
        EXECUTE format('DROP TABLE telemetry.%I', part.relname);
        dropped := dropped + 1;
    END LOOP;
    RETURN dropped;
END $$;

SELECT telemetry.ensure_partitions(8, 3);

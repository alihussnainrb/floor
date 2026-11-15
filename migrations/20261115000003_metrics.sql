-- Metrics kept by floord itself, in place of VictoriaMetrics: each series once, then one row per
-- sampling (every 30 s) holding every series' value, in the order of a layout of series ids.
-- Kept 7 days by default.
CREATE TABLE ops.series (
    id     integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name   text NOT NULL,
    -- Every label but the name.
    labels jsonb NOT NULL DEFAULT '{}',
    UNIQUE (name, labels)
);

-- The series ids of a sampling, ascending; a new layout only when the set of series changes.
CREATE TABLE ops.layouts (
    id  integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    ids integer[] NOT NULL
);

CREATE TABLE ops.samples (
    time   timestamptz PRIMARY KEY,
    layout integer NOT NULL,
    -- vals[i] belongs to the layout's ids[i].
    vals   double precision[] NOT NULL
);

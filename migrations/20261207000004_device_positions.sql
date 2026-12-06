-- Devices on a map: where each device is, the trail of those that move, geofences whose
-- crossings run rules, and the basemap each project draws on. Positions are PostGIS points in
-- Floor's database, beside the telemetry they come from.
CREATE EXTENSION IF NOT EXISTS postgis;

CREATE SCHEMA geo;

-- How a device type's devices get a position: they report it in telemetry (two of the type's
-- fields), each one is set by hand, or they have none.
CREATE TABLE geo.type_positions (
    project_id     uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    kind           text NOT NULL,
    source         text NOT NULL CHECK (source IN ('reported', 'set', 'none')),
    lat_field      text,
    lon_field      text,
    accuracy_field text,
    heading_field  text,
    speed_field    text,
    -- The trail: kept this long, a new point only once the device moved this far.
    keep_days      integer NOT NULL DEFAULT 30 CHECK (keep_days BETWEEN 1 AND 365),
    min_move_m     integer NOT NULL DEFAULT 25 CHECK (min_move_m BETWEEN 0 AND 1000),
    updated_by     text NOT NULL,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, kind),
    CHECK (source <> 'reported' OR (lat_field IS NOT NULL AND lon_field IS NOT NULL))
);

-- Each device's newest position.
CREATE TABLE geo.positions (
    device_id  uuid PRIMARY KEY REFERENCES devices.devices (id) ON DELETE CASCADE,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    at         geography (Point, 4326) NOT NULL,
    accuracy_m real,
    heading    real,
    speed_kmh  real,
    source     text NOT NULL CHECK (source IN ('reported', 'set')),
    ts         timestamptz NOT NULL,
    -- Who placed it, for positions set by hand.
    set_by     text
);
CREATE INDEX positions_project ON geo.positions (project_id);

-- Where reporting devices have been.
CREATE TABLE geo.trail (
    device_id  uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    project_id uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    ts         timestamptz NOT NULL,
    at         geography (Point, 4326) NOT NULL,
    speed_kmh  real,
    PRIMARY KEY (device_id, ts)
);
CREATE INDEX trail_project_ts ON geo.trail (project_id, ts);

-- An area on the map. A circle is kept as its centre and radius and, like a polygon, as the
-- area that's checked.
CREATE TABLE geo.geofences (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (name ~ '^[a-z0-9][a-z0-9-]{0,38}$'),
    title       text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 80),
    shape       text NOT NULL CHECK (shape IN ('polygon', 'circle')),
    -- [[lon, lat], ...] for a polygon (not closed); [lon, lat] for a circle's centre.
    points      jsonb NOT NULL,
    radius_m    real CHECK (radius_m IS NULL OR radius_m BETWEEN 10 AND 100000),
    area        geography (Polygon, 4326) NOT NULL,
    -- Only devices of this type cross it; none means every type with a position.
    device_type text,
    -- A device counts as crossed once it has been on the new side this long.
    dwell_secs  integer NOT NULL DEFAULT 30 CHECK (dwell_secs BETWEEN 0 AND 3600),
    updated_by  text NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, name),
    CHECK ((shape = 'circle') = (radius_m IS NOT NULL))
);
CREATE INDEX geofences_area ON geo.geofences USING gist (area);

-- Which side of each geofence a device is on, and since when; `pending_since` is when it was
-- first seen on the other side, while that waits out the geofence's dwell.
CREATE TABLE geo.sides (
    geofence_id   uuid NOT NULL REFERENCES geo.geofences (id) ON DELETE CASCADE,
    device_id     uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    inside        boolean NOT NULL,
    since         timestamptz NOT NULL,
    pending_since timestamptz,
    PRIMARY KEY (geofence_id, device_id)
);
CREATE INDEX sides_device ON geo.sides (device_id);

-- Each time a device arrived in or left a geofence, kept 90 days.
CREATE TABLE geo.crossings (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    geofence_id uuid NOT NULL REFERENCES geo.geofences (id) ON DELETE CASCADE,
    device_id   uuid NOT NULL REFERENCES devices.devices (id) ON DELETE CASCADE,
    hardware_id text NOT NULL,
    arrived     boolean NOT NULL,
    at          timestamptz NOT NULL
);
CREATE INDEX crossings_recent ON geo.crossings (project_id, at DESC);
CREATE INDEX crossings_geofence ON geo.crossings (geofence_id, at DESC);

-- What a project's maps draw on. No row: OpenFreeMap, following the console's theme, fitting
-- all devices.
CREATE TABLE geo.map_settings (
    project_id  uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    basemap     text NOT NULL DEFAULT 'openfreemap' CHECK (basemap IN ('openfreemap', 'style')),
    -- A MapLibre style URL; `{key}` in it is replaced by `style_key`.
    style_url   text CHECK (style_url IS NULL OR (style_url ~ '^https://' AND length(style_url) <= 500)),
    -- A browser key from the map provider: every visitor's browser sees it.
    style_key   text CHECK (style_key IS NULL OR length(style_key) <= 200),
    theme       text NOT NULL DEFAULT 'auto' CHECK (theme IN ('light', 'dark', 'auto')),
    -- {"lat": .., "lon": .., "zoom": ..}; none fits all devices.
    start_view  jsonb,
    units       text NOT NULL DEFAULT 'km' CHECK (units IN ('km', 'mi')),
    updated_by  text NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CHECK (basemap <> 'style' OR style_url IS NOT NULL)
);

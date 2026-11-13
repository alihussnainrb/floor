-- Inlights Maps (Phase 10a): what mapsd kept in its own database, now in Floor's. The API on
-- the maps hostnames is the same version 1 contract (inlights-maps docs/api.md).
CREATE EXTENSION IF NOT EXISTS postgis;

CREATE SCHEMA maps;

-- Who owns layers and keys: a layer `traffic.junctions` belongs to the owner `traffic`. An
-- owner is usually one Floor project (its things and live values then reach that project's
-- realtime hub too); `maps` is the platform's own.
CREATE TABLE maps.owners (
    id         text PRIMARY KEY CHECK (id ~ '^[a-z][a-z0-9-]{1,30}$'),
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    project_id uuid REFERENCES core.projects (id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

INSERT INTO maps.owners (id, name) VALUES
    ('maps', 'Inlights Maps'),
    ('traffic', 'Smart Traffic'),
    ('street-lights', 'Street Lights'),
    ('parking', 'Smart Parking'),
    ('public-app', 'Public app');

-- Map keys: `ilm_<kind letter>_<32 characters>`, stored as SHA-256. `stops_at` ends a key: a
-- revoked key now, a rotated key's old secret after 24 hours.
CREATE TABLE maps.keys (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    owner           text NOT NULL REFERENCES maps.owners ON DELETE CASCADE,
    name            text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    kind            text NOT NULL CHECK (kind IN ('server', 'browser', 'public')),
    prefix          text NOT NULL,
    hash            bytea NOT NULL UNIQUE,
    origins         text[] NOT NULL DEFAULT '{}',
    allow_no_origin boolean NOT NULL DEFAULT false,
    rpm             integer NOT NULL CHECK (rpm BETWEEN 1 AND 1000000),
    created_by      text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    stops_at        timestamptz,
    last_used_at    timestamptz
);

CREATE INDEX keys_owner ON maps.keys (owner);

CREATE TABLE maps.layers (
    id            text PRIMARY KEY CHECK (id ~ '^[a-z][a-z0-9-]*\.[a-z][a-z0-9_-]{0,40}$'),
    owner         text NOT NULL REFERENCES maps.owners,
    name          text NOT NULL,
    geometry_type text NOT NULL CHECK (geometry_type IN ('point', 'line', 'polygon')),
    visibility    text NOT NULL DEFAULT 'shared' CHECK (visibility IN ('private', 'shared', 'public')),
    public_fields text[] NOT NULL DEFAULT '{}',
    style         jsonb NOT NULL DEFAULT '{}',
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    last_sync_at  timestamptz
);

-- The platform's own layer: every signalised junction in OpenStreetMap, each `linked` while a
-- product's thing names it as its `signal_id`, `unmanaged` otherwise.
INSERT INTO maps.layers (id, owner, name, geometry_type, visibility, style) VALUES
    ('maps.signals', 'maps', 'Signalised junctions', 'point', 'shared',
     '{"icon": "signal", "minzoom": 11, "rotate": null, "label": false,
       "colors": {"unmanaged": "#8B95A1", "smart": "#12805C", "linked": "#12805C"},
       "status_words": {"unmanaged": "Not managed", "smart": "Smart Traffic",
                        "linked": "Linked to a junction we run"}}');

CREATE TABLE maps.features (
    layer_id      text NOT NULL REFERENCES maps.layers ON DELETE CASCADE,
    external_id   text NOT NULL CHECK (external_id ~ '^[A-Za-z0-9._:-]{1,128}$'),
    geom          geometry(Geometry, 4326) NOT NULL,
    name          text NOT NULL DEFAULT '',
    kind          text NOT NULL DEFAULT '',
    properties    jsonb NOT NULL DEFAULT '{}',
    status        text NOT NULL DEFAULT '',
    status_detail text NOT NULL DEFAULT '',
    status_at     timestamptz,
    -- What the thing shows now ({"aspect": "green", "slice": 0}); never part of a diff.
    live          jsonb,
    live_at       timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    deleted_at    timestamptz,
    PRIMARY KEY (layer_id, external_id)
);

CREATE INDEX features_geom ON maps.features USING gist (geom) WHERE deleted_at IS NULL;
CREATE INDEX features_live ON maps.features (layer_id) WHERE deleted_at IS NULL;
CREATE INDEX features_signal_id ON maps.features ((properties->>'signal_id'))
    WHERE deleted_at IS NULL AND properties ? 'signal_id';

-- A thing's history in words ("Moved 12 m", "Now Offline"), kept 30 days.
CREATE TABLE maps.feature_events (
    id          bigserial PRIMARY KEY,
    layer_id    text NOT NULL,
    external_id text NOT NULL,
    at          timestamptz NOT NULL DEFAULT now(),
    text        text NOT NULL
);

CREATE INDEX feature_events_thing ON maps.feature_events (layer_id, external_id, at DESC);

CREATE TABLE maps.usage_daily (
    key_id  uuid NOT NULL REFERENCES maps.keys ON DELETE CASCADE,
    day     date NOT NULL,
    class   text NOT NULL,
    count   bigint NOT NULL DEFAULT 0,
    errors  bigint NOT NULL DEFAULT 0,
    limited bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (key_id, day, class)
);

-- One vector tile of the things in `wanted` (the layers the caller can see), as mapsd's Martin
-- function made it: one `things` layer, with each thing's live value for the drawings.
CREATE FUNCTION maps.things(z integer, x integer, y integer, wanted text[])
RETURNS bytea AS $$
    SELECT ST_AsMVT(tile, 'things', 4096, 'geom') FROM (
        SELECT
            ST_AsMVTGeom(ST_Transform(f.geom, 3857), ST_TileEnvelope(z, x, y), 4096, 64, true) AS geom,
            f.layer_id || '/' || f.external_id AS fid,
            f.layer_id AS layer,
            f.external_id AS id,
            f.name,
            f.kind,
            f.status,
            CASE WHEN jsonb_typeof(f.properties->'heading') = 'number'
                 THEN (f.properties->>'heading')::float8 END AS heading,
            nullif(left(f.properties->>'label', 40), '') AS label,
            CASE WHEN f.live->>'aspect' IN ('green', 'amber', 'red', 'grey')
                 THEN f.live->>'aspect' END AS aspect,
            CASE WHEN jsonb_typeof(f.live->'slice') = 'number'
                 THEN least(greatest(round((f.live->>'slice')::numeric), -1), 1000)::integer END AS slice,
            CASE WHEN jsonb_typeof(f.properties->'phases') = 'number'
                 THEN least(greatest(round((f.properties->>'phases')::numeric), 0), 1000)::integer END AS slices
        FROM maps.features f
        WHERE f.deleted_at IS NULL
          AND f.layer_id = ANY (wanted)
          AND f.geom && ST_Transform(ST_TileEnvelope(z, x, y, margin => 0.03), 4326)
    ) AS tile
    WHERE geom IS NOT NULL
$$ LANGUAGE sql STABLE PARALLEL SAFE;

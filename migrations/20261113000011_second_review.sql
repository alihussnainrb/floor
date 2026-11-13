-- Second review (13 November 2026).

-- When an authorization code was presented again: what it issued is revoked, even when the
-- second use comes before the first exchange has finished.
ALTER TABLE identity.oidc_codes ADD COLUMN IF NOT EXISTS reused_at timestamptz;

-- Map tiles: a thing's `phases` (how its drawing is sliced) goes only to callers that may see
-- it: everyone but public keys, and public keys only where the layer lists it as public.
DROP FUNCTION IF EXISTS maps.things(integer, integer, integer, text[]);
CREATE FUNCTION maps.things(z integer, x integer, y integer, wanted text[], phased text[])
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
            CASE WHEN f.layer_id = ANY (phased) AND jsonb_typeof(f.properties->'phases') = 'number'
                 THEN least(greatest(round((f.properties->>'phases')::numeric), 0), 1000)::integer END AS slices
        FROM maps.features f
        WHERE f.deleted_at IS NULL
          AND f.layer_id = ANY (wanted)
          AND f.geom && ST_Transform(ST_TileEnvelope(z, x, y, margin => 0.03), 4326)
    ) AS tile
    WHERE geom IS NOT NULL
$$ LANGUAGE sql STABLE PARALLEL SAFE;

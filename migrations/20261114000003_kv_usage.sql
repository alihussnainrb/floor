-- What each project's KV holds, kept up to date by a trigger, so a write checks the quota
-- without adding up every entry; a write locks its project's row, so two at once can't both
-- squeeze past the limit.
CREATE TABLE data.kv_usage (
    project_id uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    keys       bigint NOT NULL DEFAULT 0,
    bytes      bigint NOT NULL DEFAULT 0
);

INSERT INTO data.kv_usage (project_id, keys, bytes)
SELECT project_id, count(*), coalesce(sum(octet_length(value)), 0)
  FROM data.kv_entries
 GROUP BY project_id;

CREATE FUNCTION data.kv_usage_track() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP IN ('UPDATE', 'DELETE') THEN
        UPDATE data.kv_usage
           SET keys = keys - 1, bytes = bytes - octet_length(OLD.value)
         WHERE project_id = OLD.project_id;
    END IF;
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        INSERT INTO data.kv_usage (project_id, keys, bytes)
        VALUES (NEW.project_id, 1, octet_length(NEW.value))
        ON CONFLICT (project_id) DO UPDATE
           SET keys = data.kv_usage.keys + 1, bytes = data.kv_usage.bytes + EXCLUDED.bytes;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER kv_usage AFTER INSERT OR UPDATE OR DELETE ON data.kv_entries
    FOR EACH ROW EXECUTE FUNCTION data.kv_usage_track();

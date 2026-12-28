-- Every call of a project's functions, kept for a day: requests, events, jobs and scheduled runs,
-- one row per try (docs/functions.md, "Every call").
--
-- A row is written once, when its call is over; until then floord has it in memory. Rows are in
-- partitions of three hours by their id, a UUID v7 that says when the call began, and go a
-- partition at a time.
--
-- The partitions are unlogged: at 50,000 calls a day, what's gone tomorrow would otherwise be most
-- of what the write-ahead log and the backups in S3 hold. After a crash of Postgres they're empty.

CREATE SCHEMA functions;

CREATE TABLE functions.calls (
    -- No reference to core.projects: making and dropping partitions would lock it. A trigger below
    -- clears a deleted project's.
    project_id     uuid NOT NULL,
    id             uuid NOT NULL,
    -- request, mqtt, device, event, job or cron.
    kind           text NOT NULL,
    -- A request's path (without its query), or the handler.
    what           text NOT NULL,
    -- What an event was about, for people: "500 messages", "GW-0141 online", "zone 6".
    about          text,
    method         text,
    -- ok, rejected (4xx), failed (5xx or no answer) and left (the caller went first) for requests;
    -- ok, retried, dropped and rejected for events.
    result         text NOT NULL,
    status         integer,
    -- What went wrong: the start of the answer, or what Floor says.
    why            text,
    -- The same for every try of an event; a job's own id.
    event_id       uuid,
    attempt        integer NOT NULL,
    -- How many tries it gets.
    tries          integer NOT NULL,
    -- Waited for its turn, waited for an instance to start (null when one ran), and ran.
    queue_ms       bigint NOT NULL,
    start_ms       bigint,
    ran_ms         bigint NOT NULL,
    -- Others that waited for the same start.
    waited_with    integer,
    instance_since timestamptz,
    deployment     text NOT NULL,
    -- Who called, from a token Floor checked: user, service or device, and its id.
    caller_kind    text,
    caller_id      text,
    agent          text,
    -- The start of an event as the handler got it, and all of its bytes. Never a request's.
    body           text,
    body_bytes     bigint,
    -- What it printed: [{at, level, text}], the last ones, and how many were left out.
    lines          jsonb NOT NULL,
    lines_lost     integer NOT NULL,
    PRIMARY KEY (project_id, id)
) PARTITION BY RANGE (id);

-- What went wrong is looked for the most; so are all tries of one event.
CREATE INDEX calls_not_ok ON functions.calls (project_id, id) WHERE result <> 'ok';
CREATE INDEX calls_event ON functions.calls (project_id, event_id)
    WHERE event_id IS NOT NULL AND (attempt > 1 OR result <> 'ok');

-- Calls that weren't kept, per hour: a project keeps a share of what this may take.
CREATE UNLOGGED TABLE functions.calls_left_out (
    project_id uuid NOT NULL,
    hour       timestamptz NOT NULL,
    calls      bigint NOT NULL,
    PRIMARY KEY (project_id, hour)
);

-- The lowest UUID v7 of a time.
CREATE FUNCTION functions.first_id(t timestamptz) RETURNS uuid
LANGUAGE sql IMMUTABLE AS $$
    SELECT (lpad(to_hex((extract(epoch FROM t) * 1000)::bigint), 12, '0') || repeat('0', 20))::uuid
$$;

-- Makes the partitions from now to six hours on, and drops those wholly older than `keep`; then,
-- while all of them together take more than `most` bytes, the oldest. Returns how many went for
-- their size.
CREATE FUNCTION functions.turn_calls(keep interval, most bigint) RETURNS integer
LANGUAGE plpgsql AS $$
DECLARE
    width constant interval := '3 hours';
    first constant timestamptz :=
        date_bin(width, now(), timestamptz '2020-01-01 00:00:00+00');
    begins timestamptz;
    part record;
    name text;
    early integer := 0;
BEGIN
    FOR begins IN SELECT generate_series(first - width, first + 2 * width, width) LOOP
        name := 'calls_' || to_char(begins AT TIME ZONE 'UTC', 'YYYYMMDDHH24');
        IF to_regclass('functions.' || name) IS NULL THEN
            EXECUTE format(
                'CREATE UNLOGGED TABLE functions.%I PARTITION OF functions.calls
                    FOR VALUES FROM (%L) TO (%L)',
                name, functions.first_id(begins), functions.first_id(begins + width));
        END IF;
    END LOOP;
    FOR part IN
        SELECT c.relname, pg_total_relation_size(c.oid) AS bytes,
               sum(pg_total_relation_size(c.oid)) OVER (ORDER BY c.relname DESC) AS so_far,
               to_timestamp(substr(c.relname, 7) || '+00', 'YYYYMMDDHH24TZH') AS begins
          FROM pg_inherits i
          JOIN pg_class c ON c.oid = i.inhrelid
         WHERE i.inhparent = 'functions.calls'::regclass
         ORDER BY c.relname
    LOOP
        IF part.begins + width < now() - keep THEN
            EXECUTE format('DROP TABLE functions.%I', part.relname);
        ELSIF part.so_far > most AND part.begins < first THEN
            EXECUTE format('DROP TABLE functions.%I', part.relname);
            early := early + 1;
        END IF;
    END LOOP;
    DELETE FROM functions.calls_left_out WHERE hour < now() - keep - interval '1 hour';
    RETURN early;
END $$;

CREATE FUNCTION functions.project_deleted() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM functions.calls WHERE project_id = OLD.id;
    DELETE FROM functions.calls_left_out WHERE project_id = OLD.id;
    RETURN NULL;
END $$;
CREATE TRIGGER functions_calls_go AFTER DELETE ON core.projects
    FOR EACH ROW EXECUTE FUNCTION functions.project_deleted();

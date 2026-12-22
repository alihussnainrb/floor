-- A project's functions (docs/functions.md): a route to them has no upstream, floord starts what
-- serves it when a request comes.
ALTER TABLE gateway.routes DROP CONSTRAINT routes_kind_check;
ALTER TABLE gateway.routes ADD CONSTRAINT routes_kind_check
    CHECK (kind IN ('upstream', 'floor', 'media', 'mqtt', 'redirect', 'functions'));

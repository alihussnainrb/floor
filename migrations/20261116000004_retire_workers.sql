-- Workers (WebAssembly components run inside floord) are retired: product code runs as framework
-- backends (floor-app@). Their routes, deploy targets, versions, runs and logs go with them.
DELETE FROM gateway.routes WHERE kind = 'worker';
ALTER TABLE gateway.routes DROP CONSTRAINT routes_kind_check;
ALTER TABLE gateway.routes ADD CONSTRAINT routes_kind_check
    CHECK (kind IN ('upstream', 'floor', 'media', 'mqtt', 'redirect'));
ALTER TABLE gateway.routes DROP COLUMN worker;

DELETE FROM deploys.targets WHERE kind = 'worker';
ALTER TABLE deploys.targets DROP CONSTRAINT targets_kind_check;
ALTER TABLE deploys.targets ADD CONSTRAINT targets_kind_check CHECK (kind IN ('site', 'app'));

DROP SCHEMA runtime CASCADE;

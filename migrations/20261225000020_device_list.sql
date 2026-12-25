-- One project's devices by state: the counts on every console page, and the device list's filters.
-- Without it Postgres reads every project's devices for them. `last_seen_at` stays out of it: it
-- changes with every message, and an index on it would make each of those writes dearer.
CREATE INDEX devices_project_state_idx
    ON devices.devices (project_id, status, online, hardware_id);

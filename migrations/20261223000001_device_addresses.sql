-- Devices talk to Floor at their project's own address (`gate.example.com`), as well as at
-- Floor's.
ALTER TABLE devices.devices
    -- The URL the device last signed in at (`https://gate.example.com`): where Floor Connect
    -- rings it. NULL for one that signs in through its product's backend.
    ADD COLUMN address   text,
    -- The hostname it last connected to MQTT at. NULL when Floor can't tell (plain MQTT).
    ADD COLUMN mqtt_host text;

-- The projects that have devices, or are set up for them. Their addresses need a certificate
-- even when nothing is deployed there. Not every project's: Let's Encrypt limits how many new
-- ones a domain gets in a week.
CREATE VIEW devices.projects AS
    SELECT p.id, p.slug
      FROM core.projects p
     WHERE EXISTS (SELECT 1 FROM devices.devices d WHERE d.project_id = p.id)
        OR EXISTS (SELECT 1 FROM devices.claim_codes c WHERE c.project_id = p.id)
        OR EXISTS (SELECT 1 FROM devices.types t WHERE t.project_id = p.id)
        OR EXISTS (SELECT 1 FROM devices.enrollment_groups g WHERE g.project_id = p.id);

-- Hostnames that were a project's address on Floor's domain (`[deploys] projects_domain`) while it
-- had devices. Firmware has them built in, so there Floor goes on answering devices ahead of the
-- project's apps after the domain changes.
ALTER TABLE core.project_hostnames
    ADD COLUMN from_floor boolean NOT NULL DEFAULT false;

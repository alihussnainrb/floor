-- What a review of billing found before it's turned on for real teams.

-- Usage belongs to the team that used it, not to a slug: a deleted project's usage stays on its
-- team's bill, and a new project that takes the slug starts at nothing. No team (a project
-- made before teams): counted, never billed.
ALTER TABLE billing.usage
    ADD COLUMN org_id uuid REFERENCES identity.orgs (id) ON DELETE CASCADE,
    -- For a level (devices, database and file bytes): what it was last. `quantity` keeps the
    -- day's highest, for the bill; Free's caps use this one, so going under a cap lifts it.
    ADD COLUMN latest bigint CHECK (latest >= 0);
UPDATE billing.usage u SET org_id = p.org_id FROM core.projects p WHERE p.slug = u.project;
ALTER TABLE billing.usage DROP CONSTRAINT usage_pkey;
CREATE UNIQUE INDEX usage_team_project_day_meter_key
    ON billing.usage (org_id, project, day, meter) NULLS NOT DISTINCT;

ALTER TABLE billing.accounts
    -- Paddle doesn't send events in order: an event older than the newest one applied is left
    -- out. The card comes from transactions, the rest from the subscription.
    ADD COLUMN subscription_event_at timestamptz,
    ADD COLUMN card_event_at timestamptz,
    -- The checkout an owner opened and hasn't paid: opened again rather than a second one made,
    -- so two tabs can't pay twice.
    ADD COLUMN checkout_transaction_id text;
ALTER TABLE billing.receipts ADD COLUMN event_at timestamptz;

ALTER TABLE billing.charges
    -- Charged at once (the team is leaving Paid) rather than with the renewal: Paddle forgives
    -- what waits for a renewal that never comes.
    ADD COLUMN immediately boolean NOT NULL DEFAULT false,
    -- Paddle refused it for good (the card was declined): not tried again.
    ADD COLUMN gave_up boolean NOT NULL DEFAULT false;

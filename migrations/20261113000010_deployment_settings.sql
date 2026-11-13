-- Each deployment keeps the settings (port, health path, SPA, memory) and production hostname
-- it was announced with: a preview's settings no longer change production, and a rollback runs
-- the old image with the old port. NULL on older rows, which fall back to the target's.
ALTER TABLE deploys.deployments
    ADD COLUMN IF NOT EXISTS settings jsonb,
    ADD COLUMN IF NOT EXISTS hostname text;

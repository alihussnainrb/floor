-- Phase 11a: schema fixes from the review of 13 November 2026 (docs/reviews/2026-11-13.md).

-- Webhook retention and event deletes look deliveries up by event.
CREATE INDEX IF NOT EXISTS deliveries_event_idx ON webhooks.deliveries (event_id);

-- Job retention filters on state and finish time only.
CREATE INDEX IF NOT EXISTS jobs_finished_retention_idx ON jobs.jobs (finished_at)
    WHERE state IN ('done', 'failed');

-- An inbound WhatsApp message is stored once, however often OpenWA delivers it.
CREATE UNIQUE INDEX IF NOT EXISTS messages_inbound_whatsapp_ref_key ON notify.messages (provider_ref)
    WHERE channel = 'whatsapp' AND direction = 'in' AND provider_ref IS NOT NULL;

-- Expired sign-in requests, codes, sessions and refresh tokens are pruned by expiry.
CREATE INDEX IF NOT EXISTS oidc_requests_expires_idx ON identity.oidc_requests (expires_at);
CREATE INDEX IF NOT EXISTS oidc_codes_expires_idx ON identity.oidc_codes (expires_at);
CREATE INDEX IF NOT EXISTS sessions_expires_idx ON identity.sessions (expires_at);
CREATE INDEX IF NOT EXISTS refresh_tokens_expires_idx ON identity.refresh_tokens (expires_at);

-- The refresh-token family an authorization code issued, revoked if the code is used twice.
ALTER TABLE identity.oidc_codes ADD COLUMN IF NOT EXISTS family_id uuid;

-- The stored file's ETag when a release was verified: offers stop if the file changes after.
ALTER TABLE releases.releases ADD COLUMN IF NOT EXISTS etag text;

-- Each deployment keeps the settings (port, health path, SPA, memory) and production hostname
-- it was announced with: a preview's settings no longer change production, and a rollback runs
-- the old image with the old port. NULL on older rows, which fall back to the target's.
ALTER TABLE deploys.deployments
    ADD COLUMN IF NOT EXISTS settings jsonb,
    ADD COLUMN IF NOT EXISTS hostname text;

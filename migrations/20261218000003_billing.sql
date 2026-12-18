-- Billing: what each project uses per day, each team's plan and spend limit, the emails sent
-- as it nears the limit, the usage charged to Paddle, receipts, and Paddle's webhook events.
-- Prices aren't here: they're in floord's prices file (crates/floord/src/billing/prices.toml).
CREATE SCHEMA billing;

-- Counters add up over the day (function calls, messages); levels keep the day's highest
-- (devices, database and file bytes). `project` is the slug: a deleted project's usage stays
-- on the bill it was used in.
CREATE TABLE billing.usage (
    project  text NOT NULL,
    day      date NOT NULL,
    meter    text NOT NULL,
    quantity bigint NOT NULL CHECK (quantity >= 0),
    PRIMARY KEY (project, day, meter)
);
CREATE INDEX usage_day_idx ON billing.usage (day);

-- A team's plan. No row: Free. Paid comes from Paddle's webhooks once checkout completes.
CREATE TABLE billing.accounts (
    org_id                 uuid PRIMARY KEY REFERENCES identity.orgs (id) ON DELETE CASCADE,
    plan                   text NOT NULL DEFAULT 'free' CHECK (plan IN ('free', 'paid')),
    -- Usage past the allowance a period may reach, in cents. NULL: no limit.
    spend_limit_cents      integer DEFAULT 5000 CHECK (spend_limit_cents >= 0),
    paddle_customer_id     text,
    paddle_subscription_id text UNIQUE,
    -- Paddle's subscription status: active, past_due, paused, canceled, trialing.
    subscription_status    text,
    -- Moving to Free at the end of the period (the subscription is set to cancel).
    cancel_at              timestamptz,
    card_brand             text,
    card_last4             text,
    card_expires           text,
    paid_since             timestamptz,
    -- The Paddle billing period now; Free teams use calendar months.
    period_start           timestamptz,
    period_end             timestamptz,
    -- When usage reached the spend limit this period, and when a payment first failed.
    limit_reached_at       timestamptz,
    past_due_since         timestamptz,
    updated_at             timestamptz NOT NULL DEFAULT now()
);

-- The 50%, 80% and 100% emails, once per period.
CREATE TABLE billing.notices (
    org_id       uuid NOT NULL REFERENCES identity.orgs (id) ON DELETE CASCADE,
    period_start timestamptz NOT NULL,
    percent      integer NOT NULL CHECK (percent IN (50, 80, 100)),
    sent_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, period_start, percent)
);

-- A period's usage, charged to the subscription once (it bills with the renewal).
CREATE TABLE billing.charges (
    org_id       uuid NOT NULL REFERENCES identity.orgs (id) ON DELETE CASCADE,
    period_start timestamptz NOT NULL,
    period_end   timestamptz NOT NULL,
    amount_cents integer NOT NULL CHECK (amount_cents >= 0),
    lines        jsonb NOT NULL,
    charged_at   timestamptz,
    error        text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, period_start)
);

-- Paddle's transactions for a team: what it paid (or failed to).
CREATE TABLE billing.receipts (
    id             text PRIMARY KEY,
    org_id         uuid NOT NULL REFERENCES identity.orgs (id) ON DELETE CASCADE,
    status         text NOT NULL,
    amount_cents   integer NOT NULL,
    currency       text NOT NULL,
    invoice_number text,
    billed_at      timestamptz,
    period_start   timestamptz,
    period_end     timestamptz,
    updated_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX receipts_org_idx ON billing.receipts (org_id, billed_at DESC);

-- Every webhook event once: Paddle retries, and order isn't guaranteed.
CREATE TABLE billing.paddle_events (
    id          text PRIMARY KEY,
    type        text NOT NULL,
    occurred_at timestamptz,
    received_at timestamptz NOT NULL DEFAULT now(),
    payload     jsonb NOT NULL,
    error       text
);

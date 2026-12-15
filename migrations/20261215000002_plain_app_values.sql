-- App values can be plain as well as secret. Plain ones are still sealed at rest, like deploy
-- variables, but the console shows them. Every value already stored stays secret.
ALTER TABLE core.secrets ADD COLUMN secret boolean NOT NULL DEFAULT true;

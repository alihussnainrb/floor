-- Projects whose backend isn't on the Rust framework declare their `app:` channels in the realtime
-- settings (`PUT …/realtime/settings {"channels": […]}`). Those rows stay when a framework
-- backend goes live, which replaces only what a backend declared.
ALTER TABLE core.realtime_channels
    ADD COLUMN from_settings boolean NOT NULL DEFAULT false;

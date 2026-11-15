-- A project's colour in the console: the strip across the top, its switcher button and its
-- avatar. NULL means the console picks one from the slug.
ALTER TABLE core.projects
    ADD COLUMN color text CHECK (color ~ '^#[0-9a-f]{6}$');

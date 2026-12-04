-- Device types: what a kind of device reports, what you can set on it and which commands it
-- takes. Each published definition is a new, immutable version. A device's `kind` names its
-- type's slug; `type_version` is the definition it says it speaks.

CREATE TABLE devices.types (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id  uuid NOT NULL REFERENCES core.projects (id) ON DELETE CASCADE,
    slug        text NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9-]{0,39}$'),
    name        text NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    description text NOT NULL DEFAULT '' CHECK (length(description) <= 300),
    -- The newest published version.
    version     integer NOT NULL CHECK (version >= 1),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, slug)
);

CREATE TABLE devices.type_versions (
    type_id      uuid NOT NULL REFERENCES devices.types (id) ON DELETE CASCADE,
    version      integer NOT NULL CHECK (version >= 1),
    -- The parsed definition: telemetry, settings and commands as ordered arrays.
    definition   jsonb NOT NULL,
    -- The TOML it was published from.
    source       text NOT NULL CHECK (length(source) <= 65536),
    -- 'first' for version 1; otherwise whether devices on the previous version still fit.
    change       text NOT NULL CHECK (change IN ('first', 'compatible', 'breaking')),
    -- What changed, in sentences, e.g. "Added the setting dim_on_fault".
    changes      jsonb NOT NULL DEFAULT '[]',
    published_by text NOT NULL,
    published_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (type_id, version)
);

ALTER TABLE devices.devices
    ADD COLUMN type_version integer CHECK (type_version >= 1);

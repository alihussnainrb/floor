-- InLights' own packages, served by floord as private registries: Cargo at /packages/cargo/
-- and npm at /packages/npm/. Everything is here, the files too: they're small (a crate or a
-- tarball, 50 MB at most), go out with the database's backups, and a version is never listed
-- without its file.
CREATE SCHEMA packages;

CREATE TABLE packages.packages (
    id          uuid PRIMARY KEY,
    registry    text NOT NULL CHECK (registry IN ('cargo', 'npm')),
    -- Cargo: lower case, `-` and `_` alike count as one name. npm: `@inlights/sdk`.
    name        text NOT NULL,
    description text NOT NULL DEFAULT '',
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (registry, name)
);

CREATE TABLE packages.versions (
    package_id   uuid NOT NULL REFERENCES packages.packages (id) ON DELETE CASCADE,
    version      text NOT NULL,
    -- Cargo: the version's index line. npm: the version's manifest (package.json and dist).
    meta         jsonb NOT NULL,
    -- Of the .crate or .tgz file.
    sha256       text NOT NULL,
    size         bigint NOT NULL,
    yanked       boolean NOT NULL DEFAULT false,
    published_by text NOT NULL,
    published_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (package_id, version)
);

-- npm's dist-tags (`latest`, `next`).
CREATE TABLE packages.tags (
    package_id uuid NOT NULL REFERENCES packages.packages (id) ON DELETE CASCADE,
    tag        text NOT NULL,
    version    text NOT NULL,
    PRIMARY KEY (package_id, tag)
);

-- Each version's file (.crate or .tgz), apart so listing versions never reads it.
CREATE TABLE packages.files (
    package_id uuid NOT NULL,
    version    text NOT NULL,
    data       bytea NOT NULL,
    PRIMARY KEY (package_id, version),
    FOREIGN KEY (package_id, version) REFERENCES packages.versions ON DELETE CASCADE
);

-- A third kind of package: programs, as built binaries for each platform (the floor CLI's
-- releases), at /packages/binaries/. Anyone may download them; operators publish.
ALTER TABLE packages.packages DROP CONSTRAINT packages_registry_check;
ALTER TABLE packages.packages
    ADD CONSTRAINT packages_registry_check CHECK (registry IN ('cargo', 'npm', 'binaries'));

-- A binaries version has a file per platform (floor-0.2.0-x86_64-unknown-linux-gnu.tar.gz, …),
-- kept here instead of packages.files. The version's sha256 and size are of its SHA256SUMS and
-- of all its files together.
CREATE TABLE packages.assets (
    package_id uuid NOT NULL,
    version    text NOT NULL,
    name       text NOT NULL,
    sha256     text NOT NULL,
    size       bigint NOT NULL,
    data       bytea NOT NULL,
    PRIMARY KEY (package_id, version, name),
    FOREIGN KEY (package_id, version) REFERENCES packages.versions ON DELETE CASCADE
);

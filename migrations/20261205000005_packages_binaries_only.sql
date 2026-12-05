-- Floor's crates and npm packages are published to crates.io and npmjs now, so floord keeps
-- only the floor CLI's releases (binaries). The Cargo and npm packages go, with their versions,
-- dist-tags and files.
DELETE FROM packages.packages WHERE registry IN ('cargo', 'npm');

DROP TABLE packages.files;
DROP TABLE packages.tags;

ALTER TABLE packages.packages DROP CONSTRAINT packages_registry_check;
ALTER TABLE packages.packages
    ADD CONSTRAINT packages_registry_check CHECK (registry = 'binaries');

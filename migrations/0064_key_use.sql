SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5s';
-- A key can belong to one host. Zack then adds it to requests itself, and a release
-- lets the agent see it only when the person approved exactly that.
ALTER TABLE secret_versions
    ADD COLUMN use_host text CHECK (use_host ~ '^([a-z0-9-]+\.)+[a-z][a-z0-9-]*$'),
    ADD COLUMN use_place text CHECK (use_place ~ '^(bearer$|basic_user$|basic_password:|header:)'),
    ADD CONSTRAINT secret_versions_use_pair
        CHECK ((use_host IS NULL)=(use_place IS NULL)) NOT VALID;
ALTER TABLE key_batches ADD COLUMN show boolean NOT NULL DEFAULT false;
ALTER TABLE key_leases ADD COLUMN show boolean NOT NULL DEFAULT false;

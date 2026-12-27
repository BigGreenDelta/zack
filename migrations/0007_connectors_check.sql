-- For {"type": null} the key exists and the comparison is NULL, which a CHECK lets through.
-- Such a row names no provider, so it takes the one from its own column first. Forced row
-- security would hide it from an owner that is not a superuser.
ALTER TABLE connectors NO FORCE ROW LEVEL SECURITY;
UPDATE connectors SET config=jsonb_set(config,'{type}',to_jsonb(provider)),rev=rev+1,updated_at=now()
    WHERE config->>'type' IS NULL;
ALTER TABLE connectors
    DROP CONSTRAINT IF EXISTS connectors_check,
    DROP CONSTRAINT IF EXISTS connectors_type_check,
    ADD CONSTRAINT connectors_type_check CHECK (config->>'type' IS NOT NULL AND config->>'type'=provider);
ALTER TABLE connectors FORCE ROW LEVEL SECURITY;

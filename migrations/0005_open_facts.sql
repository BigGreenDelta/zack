ALTER TABLE memory_facts
    DROP CONSTRAINT IF EXISTS memory_facts_check1,
    DROP CONSTRAINT IF EXISTS memory_facts_superseded_check,
    ADD CONSTRAINT memory_facts_superseded_check
        CHECK (superseded_by IS NULL OR (superseded_by <> id AND valid_until IS NOT NULL));

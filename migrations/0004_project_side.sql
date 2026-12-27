-- A missing side is valid for every tier. Only products can specify one.
ALTER TABLE projects
    DROP CONSTRAINT projects_check,
    ADD CONSTRAINT projects_side_check
        CHECK (side IS NULL OR (tier = 'produkt' AND side IN ('sales','produkt')));

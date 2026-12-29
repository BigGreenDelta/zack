SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- The color somebody chose for a project. Without one every app picks by itself.
ALTER TABLE projects ADD COLUMN color text;
ALTER TABLE projects ADD CONSTRAINT projects_color
    CHECK (color IN ('tide','clay','moss','plum','ochre','rose','slate','pine')) NOT VALID;

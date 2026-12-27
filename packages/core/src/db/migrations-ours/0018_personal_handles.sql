-- Personal reservations use the actor ID too. No other actor may claim
-- one, including an agent of that person. Leave old, unreserved names alone.
CREATE OR REPLACE FUNCTION ours_keep_agent_handle() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF TG_OP = 'UPDATE' AND NEW.handle = OLD.handle THEN RETURN NEW; END IF;
  IF TG_OP <> 'DELETE' THEN
    DELETE FROM ours_agent_alias WHERE handle = NEW.handle AND (
      agent_id = NEW.id
      OR (NEW.kind = 'agent' AND owner_id = NEW.owner_id)
      OR (NEW.kind = 'human' AND owner_id = NEW.id)
    );
    IF EXISTS (SELECT FROM ours_agent_alias WHERE handle = NEW.handle) THEN
      RAISE unique_violation USING CONSTRAINT = 'ours_agent_handle_reserved';
    END IF;
  END IF;
  IF TG_OP = 'UPDATE' OR (TG_OP = 'DELETE' AND OLD.kind = 'agent') THEN
    INSERT INTO ours_agent_alias VALUES (OLD.handle, OLD.id, OLD.owner_id);
  END IF;
  RETURN NULL;
END $$;

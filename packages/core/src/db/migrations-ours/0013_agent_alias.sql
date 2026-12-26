CREATE TABLE "ours_agent_alias" (
	"handle" text PRIMARY KEY NOT NULL,
	"agent_id" uuid NOT NULL,
	"owner_id" uuid
);

--> statement-breakpoint
-- Run in the same transaction as the actor write, including history undo.
CREATE FUNCTION ours_keep_agent_handle() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF TG_OP = 'UPDATE' AND NEW.handle = OLD.handle THEN RETURN NEW; END IF;
  IF TG_OP <> 'DELETE' THEN
    DELETE FROM ours_agent_alias WHERE handle = NEW.handle AND (
      (NEW.kind = 'agent' AND (agent_id = NEW.id OR owner_id = NEW.owner_id))
      OR (NEW.kind = 'human' AND owner_id = NEW.id)
    );
    IF EXISTS (SELECT FROM ours_agent_alias WHERE handle = NEW.handle) THEN
      RAISE unique_violation USING CONSTRAINT = 'ours_agent_handle_reserved';
    END IF;
  END IF;
  IF TG_OP <> 'INSERT' AND OLD.kind = 'agent' THEN
    INSERT INTO ours_agent_alias VALUES (OLD.handle, OLD.id, OLD.owner_id);
  END IF;
  RETURN NULL;
END $$;
--> statement-breakpoint
CREATE TRIGGER ours_agent_handle AFTER INSERT OR UPDATE OF handle OR DELETE ON actor
FOR EACH ROW EXECUTE FUNCTION ours_keep_agent_handle();

CREATE TABLE "ours_task_expiry" (
	"id" uuid PRIMARY KEY DEFAULT '00000000-0000-4000-8000-000000000006' NOT NULL,
	"never" boolean DEFAULT false NOT NULL,
	"since" timestamp with time zone,
	CONSTRAINT "ours_task_expiry_singleton" CHECK ("ours_task_expiry"."id" = '00000000-0000-4000-8000-000000000006'::uuid)
);

--> statement-breakpoint
-- While tasks never expire, no write can give one an expiry date, wherever it
-- comes from: a new task, a cleared due day, an undo of something older.
CREATE FUNCTION ours_no_expiry() RETURNS trigger LANGUAGE plpgsql
SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  IF EXISTS (SELECT FROM ours_task_expiry WHERE never) THEN
    NEW.expires_at := NULL;
  END IF;
  RETURN NEW;
END $$;
--> statement-breakpoint
CREATE TRIGGER ours_no_expiry BEFORE INSERT OR UPDATE ON task
FOR EACH ROW WHEN (NEW.expires_at IS NOT NULL) EXECUTE FUNCTION ours_no_expiry();

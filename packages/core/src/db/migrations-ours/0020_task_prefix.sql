CREATE TABLE "ours_prefix_claim" (
	"prefix" text PRIMARY KEY NOT NULL,
	"project_id" uuid NOT NULL
);
--> statement-breakpoint
CREATE TABLE "ours_project_prefix" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"project_id" uuid NOT NULL,
	"prefix" text NOT NULL,
	CONSTRAINT "ours_project_prefix_project_id_unique" UNIQUE("project_id"),
	CONSTRAINT "ours_prefix_format" CHECK ("ours_project_prefix"."prefix" collate "C" ~ '^[A-Z][A-Z0-9]{1,9}$')
);
--> statement-breakpoint
CREATE TABLE "ours_task_number" (
	"project_id" uuid NOT NULL,
	"task_id" uuid NOT NULL,
	"number" integer NOT NULL,
	CONSTRAINT "ours_task_number_project_id_task_id_pk" PRIMARY KEY("project_id","task_id")
);
--> statement-breakpoint
ALTER TABLE "ours_project_prefix" ADD CONSTRAINT "ours_project_prefix_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "ours_number_once" ON "ours_task_number" USING btree ("project_id","number");
--> statement-breakpoint
-- Invoker rights for reads: an invisible parent cannot supply a display prefix.
-- Undo can briefly form a cycle before the hierarchy check rejects the move.
CREATE FUNCTION ours_prefix_owner(start_at uuid) RETURNS uuid
LANGUAGE sql STABLE AS $$
  WITH RECURSIVE chain AS (
    SELECT id, parent_id, ARRAY[id] AS path FROM project WHERE id = start_at
    UNION ALL
    SELECT p.id, p.parent_id, c.path || p.id FROM project p JOIN chain c ON p.id = c.parent_id
    WHERE NOT p.id = ANY(c.path)
  )
  SELECT c.id FROM chain c JOIN ours_project_prefix f ON f.project_id = c.id
  ORDER BY cardinality(c.path) LIMIT 1
$$;
--> statement-breakpoint
-- A child with its own prefix cuts off inheritance for its entire branch.
CREATE FUNCTION ours_prefix_tasks(root uuid) RETURNS SETOF uuid
LANGUAGE sql STABLE AS $$
  WITH RECURSIVE family(id) AS (
    SELECT root
    UNION
    SELECT p.id FROM project p JOIN family f ON p.parent_id = f.id
    WHERE NOT EXISTS (SELECT FROM ours_project_prefix k WHERE k.project_id = p.id)
  )
  SELECT t.id FROM task t JOIN family f ON t.project_id = f.id
$$;
--> statement-breakpoint
-- The same transaction lock as writeTransaction, including for direct imports.
-- Only the triggers see the full tree. Reservations have no foreign keys:
-- a deletion cannot free a prefix or let a later task take an old number.
CREATE FUNCTION ours_number_task() RETURNS trigger LANGUAGE plpgsql
SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
  root uuid;
  namespace uuid;
  last_number integer;
BEGIN
  PERFORM pg_advisory_xact_lock(60217002);
  IF TG_TABLE_NAME = 'task' THEN
    root := NEW.project_id;
  ELSIF TG_TABLE_NAME = 'project' THEN
    root := NEW.id;
  ELSIF TG_OP = 'DELETE' THEN
    root := OLD.project_id;
  ELSE
    root := NEW.project_id;
    INSERT INTO ours_prefix_claim VALUES (NEW.prefix, root) ON CONFLICT DO NOTHING;
    IF NOT EXISTS (SELECT FROM ours_prefix_claim WHERE prefix = NEW.prefix AND project_id = root) THEN
      RAISE unique_violation USING MESSAGE = 'This prefix is taken.';
    END IF;
  END IF;
  namespace := ours_prefix_owner(root);
  IF namespace IS NULL THEN RETURN NULL; END IF;
  SELECT coalesce(max(number), 0) INTO last_number FROM ours_task_number WHERE project_id = namespace;
  IF TG_TABLE_NAME = 'task' THEN
    INSERT INTO ours_task_number VALUES (namespace, NEW.id, last_number + 1)
    ON CONFLICT (project_id, task_id) DO NOTHING;
  ELSE
    INSERT INTO ours_task_number
      SELECT namespace, t.id, last_number + row_number() OVER (ORDER BY t.created_at, t.num)
      FROM task t JOIN ours_prefix_tasks(root) f ON f = t.id
      WHERE NOT EXISTS (SELECT FROM ours_task_number n WHERE n.project_id = namespace AND n.task_id = t.id);
  END IF;
  RETURN NULL;
END $$;
--> statement-breakpoint
CREATE TRIGGER ours_number_task AFTER INSERT OR UPDATE OF project_id ON task
FOR EACH ROW WHEN (NEW.project_id IS NOT NULL) EXECUTE FUNCTION ours_number_task();
--> statement-breakpoint
CREATE TRIGGER ours_number_project AFTER UPDATE OF parent_id ON project
FOR EACH ROW WHEN (OLD.parent_id IS DISTINCT FROM NEW.parent_id) EXECUTE FUNCTION ours_number_task();
--> statement-breakpoint
CREATE TRIGGER ours_number_prefix AFTER INSERT OR UPDATE OR DELETE ON ours_project_prefix
FOR EACH ROW EXECUTE FUNCTION ours_number_task();
--> statement-breakpoint
-- The alias lookup may test a spelling but cannot enumerate the claims.
CREATE FUNCTION ours_claimed(candidate text, owner_id uuid DEFAULT NULL) RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp AS $$
  SELECT EXISTS (SELECT FROM ours_prefix_claim
    WHERE prefix = candidate AND (owner_id IS NULL OR project_id = owner_id))
$$;
--> statement-breakpoint
-- Row security hides both deleted projects and projects the reader cannot see.
CREATE FUNCTION ours_project_gone(owner_id uuid) RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp AS $$
  SELECT NOT EXISTS (SELECT FROM project WHERE id = owner_id)
$$;
--> statement-breakpoint
ALTER TABLE ours_task_number ENABLE ROW LEVEL SECURITY;
--> statement-breakpoint
CREATE POLICY visible_task_number ON ours_task_number FOR SELECT
USING (EXISTS (SELECT FROM public.task t WHERE t.id = task_id));

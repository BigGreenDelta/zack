CREATE TABLE "ours_text_draft" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"kind" text NOT NULL,
	"doc_id" uuid,
	"rules_id" uuid,
	"task_id" uuid,
	"text" text NOT NULL,
	"base" text NOT NULL,
	"revision" uuid DEFAULT gen_random_uuid() NOT NULL,
	"since" timestamp with time zone NOT NULL,
	"changed_at" timestamp with time zone NOT NULL,
	"changed_by" uuid,
	"contributors" uuid[] NOT NULL,
	"help_for" uuid[] DEFAULT '{}'::uuid[] NOT NULL,
	"clash" boolean DEFAULT false NOT NULL,
	"first_publication" boolean DEFAULT false NOT NULL,
	"reminded_at" timestamp with time zone,
	CONSTRAINT "ours_text_draft_doc_id_unique" UNIQUE("doc_id"),
	CONSTRAINT "ours_text_draft_rules_id_unique" UNIQUE("rules_id"),
	CONSTRAINT "ours_text_draft_task_id_unique" UNIQUE("task_id"),
	CONSTRAINT "ours_text_draft_target" CHECK (
      num_nonnulls("ours_text_draft"."doc_id", "ours_text_draft"."rules_id", "ours_text_draft"."task_id") = 1 and
      (("ours_text_draft"."kind" = 'page' and "ours_text_draft"."doc_id" is not null) or
       ("ours_text_draft"."kind" = 'rules' and "ours_text_draft"."rules_id" is not null) or
       ("ours_text_draft"."kind" = 'task' and "ours_text_draft"."task_id" is not null)))
);
--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_doc_id_doc_id_fk" FOREIGN KEY ("doc_id") REFERENCES "public"."doc"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_rules_id_ours_agent_rules_id_fk" FOREIGN KEY ("rules_id") REFERENCES "public"."ours_agent_rules"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_task_id_task_id_fk" FOREIGN KEY ("task_id") REFERENCES "public"."task"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_changed_by_actor_id_fk" FOREIGN KEY ("changed_by") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;
--> statement-breakpoint
-- Also runs when the target is deleted by cascade.
CREATE FUNCTION ours_remove_draft_notice() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  DELETE FROM inbox_item WHERE id = OLD.id AND meta->>'kind' = 'text_draft';
  RETURN NULL;
END $$;
--> statement-breakpoint
CREATE TRIGGER ours_remove_draft_notice AFTER DELETE OR UPDATE OF revision ON ours_text_draft
FOR EACH ROW WHEN (OLD.reminded_at IS NOT NULL) EXECUTE FUNCTION ours_remove_draft_notice();

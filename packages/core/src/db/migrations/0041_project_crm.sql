CREATE TABLE "crm_contact" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"project_id" uuid NOT NULL,
	"name" text NOT NULL,
	"company" text,
	"role" text,
	"email" text,
	"phone" text,
	"stage" text DEFAULT 'lead' NOT NULL,
	"value_cents" integer,
	"next_step" text,
	"next_step_on" text,
	"owner_id" uuid,
	"notes" text,
	"created_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"archived_at" timestamp with time zone,
	CONSTRAINT "crm_contact_stage" CHECK ("crm_contact"."stage" in ('lead','contacted','meeting','proposal','won','lost')),
	CONSTRAINT "crm_contact_value" CHECK ("crm_contact"."value_cents" >= 0),
	CONSTRAINT "crm_contact_lengths" CHECK (char_length("crm_contact"."name") between 1 and 160
    and coalesce(char_length("crm_contact"."company"),0) <= 160
    and coalesce(char_length("crm_contact"."role"),0) <= 120
    and coalesce(char_length("crm_contact"."email"),0) <= 200
    and coalesce(char_length("crm_contact"."phone"),0) <= 60
    and coalesce(char_length("crm_contact"."next_step"),0) <= 300
    and coalesce(char_length("crm_contact"."notes"),0) <= 8000),
	CONSTRAINT "crm_contact_next_step_on" CHECK ("crm_contact"."next_step_on" ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' and "crm_contact"."next_step_on"::date is not null or "crm_contact"."next_step_on" is null)
);
--> statement-breakpoint
CREATE TABLE "crm_interaction" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"contact_id" uuid NOT NULL,
	"project_id" uuid NOT NULL,
	"kind" text DEFAULT 'meeting' NOT NULL,
	"title" text NOT NULL,
	"summary" text,
	"occurred_at" timestamp with time zone DEFAULT now() NOT NULL,
	"meeting_id" uuid,
	"task_id" uuid,
	"actor_id" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "crm_interaction_kind" CHECK ("crm_interaction"."kind" in ('meeting','call','email','note')),
	CONSTRAINT "crm_interaction_lengths" CHECK (char_length("crm_interaction"."title") between 1 and 200 and char_length("crm_interaction"."summary") <= 8000)
);
--> statement-breakpoint
ALTER TABLE "crm_contact" ADD CONSTRAINT "crm_contact_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_contact" ADD CONSTRAINT "crm_contact_owner_id_actor_id_fk" FOREIGN KEY ("owner_id") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_contact" ADD CONSTRAINT "crm_contact_created_by_actor_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_interaction" ADD CONSTRAINT "crm_interaction_contact_id_crm_contact_id_fk" FOREIGN KEY ("contact_id") REFERENCES "public"."crm_contact"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_interaction" ADD CONSTRAINT "crm_interaction_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_interaction" ADD CONSTRAINT "crm_interaction_meeting_id_meeting_id_fk" FOREIGN KEY ("meeting_id") REFERENCES "public"."meeting"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_interaction" ADD CONSTRAINT "crm_interaction_task_id_task_id_fk" FOREIGN KEY ("task_id") REFERENCES "public"."task"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "crm_interaction" ADD CONSTRAINT "crm_interaction_actor_id_actor_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "crm_contact_project_id_stage_index" ON "crm_contact" USING btree ("project_id","stage");--> statement-breakpoint
CREATE INDEX "crm_contact_project_id_updated_at_index" ON "crm_contact" USING btree ("project_id","updated_at");--> statement-breakpoint
CREATE INDEX "crm_interaction_contact_id_occurred_at_index" ON "crm_interaction" USING btree ("contact_id","occurred_at");--> statement-breakpoint
CREATE INDEX "crm_interaction_project_id_occurred_at_index" ON "crm_interaction" USING btree ("project_id","occurred_at");
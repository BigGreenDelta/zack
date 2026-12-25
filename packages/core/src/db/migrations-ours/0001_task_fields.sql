CREATE TABLE "ours_task_field" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"project_id" uuid NOT NULL,
	"name" text NOT NULL,
	"kind" text NOT NULL,
	"sort" integer DEFAULT 0 NOT NULL,
	"choices" text[],
	"archived_at" timestamp with time zone,
	CONSTRAINT "ours_task_field_kind" CHECK ("ours_task_field"."kind" in ('text', 'number', 'date', 'choice', 'checkbox')),
	CONSTRAINT "ours_task_field_choices" CHECK (("ours_task_field"."kind" = 'choice') = ("ours_task_field"."choices" is not null))
);
--> statement-breakpoint
CREATE TABLE "ours_task_field_value" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"task_id" uuid NOT NULL,
	"field_id" uuid NOT NULL,
	"value" text NOT NULL,
	"number" double precision
);
--> statement-breakpoint
ALTER TABLE "ours_task_field" ADD CONSTRAINT "ours_task_field_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_task_field_value" ADD CONSTRAINT "ours_task_field_value_task_id_task_id_fk" FOREIGN KEY ("task_id") REFERENCES "public"."task"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_task_field_value" ADD CONSTRAINT "ours_task_field_value_field_id_ours_task_field_id_fk" FOREIGN KEY ("field_id") REFERENCES "public"."ours_task_field"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "ours_task_field_name" ON "ours_task_field" USING btree ("project_id",lower("name"));--> statement-breakpoint
CREATE UNIQUE INDEX "ours_task_field_value_once" ON "ours_task_field_value" USING btree ("task_id","field_id");--> statement-breakpoint
CREATE INDEX "ours_task_field_value_field" ON "ours_task_field_value" USING btree ("field_id");
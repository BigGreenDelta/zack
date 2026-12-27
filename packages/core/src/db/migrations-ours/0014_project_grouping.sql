CREATE TABLE "ours_project_grouping" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"project_id" uuid NOT NULL,
	"field_id" uuid NOT NULL,
	CONSTRAINT "ours_project_grouping_project_id_unique" UNIQUE("project_id")
);
--> statement-breakpoint
ALTER TABLE "ours_project_grouping" ADD CONSTRAINT "ours_project_grouping_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_project_grouping" ADD CONSTRAINT "ours_project_grouping_field_id_ours_task_field_id_fk" FOREIGN KEY ("field_id") REFERENCES "public"."ours_task_field"("id") ON DELETE cascade ON UPDATE no action;
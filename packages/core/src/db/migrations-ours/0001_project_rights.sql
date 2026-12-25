CREATE TABLE "ours_agent_project" (
	"agent_id" uuid NOT NULL,
	"project_id" uuid NOT NULL,
	"level" text NOT NULL,
	CONSTRAINT "ours_agent_project_agent_id_project_id_pk" PRIMARY KEY("agent_id","project_id"),
	CONSTRAINT "ours_agent_project_level" CHECK ("ours_agent_project"."level" in ('view', 'edit'))
);
--> statement-breakpoint
CREATE TABLE "ours_agent_set" (
	"agent_id" uuid PRIMARY KEY NOT NULL
);
--> statement-breakpoint
CREATE TABLE "ours_deleted_project" (
	"id" uuid PRIMARY KEY NOT NULL,
	"parent_id" uuid
);
--> statement-breakpoint
CREATE TABLE "ours_file_ref" (
	"file_id" uuid NOT NULL,
	"source" text NOT NULL,
	"row_id" uuid NOT NULL,
	CONSTRAINT "ours_file_ref_file_id_source_row_id_pk" PRIMARY KEY("file_id","source","row_id")
);
--> statement-breakpoint
CREATE TABLE "ours_group" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"name" text NOT NULL,
	CONSTRAINT "ours_group_name_unique" UNIQUE("name")
);
--> statement-breakpoint
CREATE TABLE "ours_group_member" (
	"group_id" uuid NOT NULL,
	"actor_id" uuid NOT NULL,
	CONSTRAINT "ours_group_member_group_id_actor_id_pk" PRIMARY KEY("group_id","actor_id")
);
--> statement-breakpoint
CREATE TABLE "ours_group_project" (
	"group_id" uuid NOT NULL,
	"project_id" uuid NOT NULL,
	"level" text NOT NULL,
	CONSTRAINT "ours_group_project_group_id_project_id_pk" PRIMARY KEY("group_id","project_id"),
	CONSTRAINT "ours_group_project_level" CHECK ("ours_group_project"."level" in ('view', 'edit'))
);
--> statement-breakpoint
CREATE TABLE "ours_token_limit" (
	"token_id" uuid PRIMARY KEY NOT NULL,
	"allowed" text NOT NULL,
	"expires_at" timestamp with time zone NOT NULL
);
--> statement-breakpoint
ALTER TABLE "ours_agent_project" ADD CONSTRAINT "ours_agent_project_agent_id_ours_agent_set_agent_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."ours_agent_set"("agent_id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_agent_set" ADD CONSTRAINT "ours_agent_set_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_file_ref" ADD CONSTRAINT "ours_file_ref_file_id_file_id_fk" FOREIGN KEY ("file_id") REFERENCES "public"."file"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_group_member" ADD CONSTRAINT "ours_group_member_group_id_ours_group_id_fk" FOREIGN KEY ("group_id") REFERENCES "public"."ours_group"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_group_member" ADD CONSTRAINT "ours_group_member_actor_id_actor_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_group_project" ADD CONSTRAINT "ours_group_project_group_id_ours_group_id_fk" FOREIGN KEY ("group_id") REFERENCES "public"."ours_group"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_token_limit" ADD CONSTRAINT "ours_token_limit_token_id_api_token_id_fk" FOREIGN KEY ("token_id") REFERENCES "public"."api_token"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ours_file_ref_row" ON "ours_file_ref" USING btree ("row_id");--> statement-breakpoint
CREATE INDEX "ours_group_member_actor" ON "ours_group_member" USING btree ("actor_id");--> statement-breakpoint
CREATE INDEX "ours_group_project_project" ON "ours_group_project" USING btree ("project_id");
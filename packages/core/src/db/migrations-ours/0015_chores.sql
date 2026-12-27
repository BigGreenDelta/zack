CREATE TABLE "ours_chore" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"job" text NOT NULL,
	"subject" jsonb NOT NULL,
	"projects" uuid[] NOT NULL,
	"request" jsonb,
	"state" text DEFAULT 'waiting' NOT NULL,
	"agent_id" uuid,
	"lease_id" uuid,
	"lease_end" timestamp with time zone,
	"attempts" integer DEFAULT 0 NOT NULL,
	"retried" boolean DEFAULT false NOT NULL,
	"finished_at" timestamp with time zone,
	"answer" jsonb,
	CONSTRAINT "ours_chore_lease_id_unique" UNIQUE("lease_id")
);
--> statement-breakpoint
CREATE TABLE "ours_chore_access" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"agent_id" uuid NOT NULL,
	"person_id" uuid NOT NULL,
	"project_id" uuid,
	"kind" text NOT NULL,
	"state" text DEFAULT 'requested' NOT NULL,
	"card_id" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "ours_chore_agent" (
	"agent_id" uuid PRIMARY KEY NOT NULL,
	"enabled" boolean DEFAULT false NOT NULL,
	"seen_at" timestamp with time zone,
	"connection_id" uuid,
	"pause_until" timestamp with time zone
);
--> statement-breakpoint
CREATE TABLE "ours_chore_pick" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"agent_id" uuid NOT NULL,
	"project_id" uuid,
	"position" integer NOT NULL
);
--> statement-breakpoint
ALTER TABLE "ours_chore" ADD CONSTRAINT "ours_chore_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_chore_access" ADD CONSTRAINT "ours_chore_access_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_chore_access" ADD CONSTRAINT "ours_chore_access_person_id_actor_id_fk" FOREIGN KEY ("person_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_chore_access" ADD CONSTRAINT "ours_chore_access_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_chore_agent" ADD CONSTRAINT "ours_chore_agent_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_chore_pick" ADD CONSTRAINT "ours_chore_pick_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_chore_pick" ADD CONSTRAINT "ours_chore_pick_project_id_project_id_fk" FOREIGN KEY ("project_id") REFERENCES "public"."project"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "ours_chore_one_lease" ON "ours_chore" USING btree ("agent_id") WHERE "ours_chore"."state" = 'leased';--> statement-breakpoint
CREATE INDEX "ours_chore_state" ON "ours_chore" USING btree ("state","created_at");--> statement-breakpoint
CREATE UNIQUE INDEX "ours_chore_one_request" ON "ours_chore_access" USING btree ("agent_id") WHERE "ours_chore_access"."state" = 'requested';--> statement-breakpoint
CREATE UNIQUE INDEX "ours_chore_scope" ON "ours_chore_pick" USING btree ("agent_id",coalesce("project_id", '00000000-0000-0000-0000-000000000000'::uuid));
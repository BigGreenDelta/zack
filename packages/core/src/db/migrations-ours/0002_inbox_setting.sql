CREATE TABLE "ours_inbox_setting" (
	"actor_id" uuid PRIMARY KEY NOT NULL,
	"suggestions" text DEFAULT 'now' NOT NULL
);
--> statement-breakpoint
ALTER TABLE "ours_inbox_setting" ADD CONSTRAINT "ours_inbox_setting_actor_id_actor_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;
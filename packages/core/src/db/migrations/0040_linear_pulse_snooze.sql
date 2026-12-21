ALTER TABLE "inbox_item" ADD COLUMN "snoozed_until" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "project" ADD COLUMN "health" text;--> statement-breakpoint
CREATE INDEX "inbox_item_actor_id_snoozed_until_index" ON "inbox_item" USING btree ("actor_id","snoozed_until");--> statement-breakpoint
ALTER TABLE "project" ADD CONSTRAINT "project_health" CHECK ("project"."health" is null or "project"."health" in ('on_track', 'at_risk', 'off_track'));
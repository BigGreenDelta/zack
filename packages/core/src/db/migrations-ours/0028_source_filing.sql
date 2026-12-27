DROP INDEX "ours_chore_one_lease";--> statement-breakpoint
ALTER TABLE "ours_chore" ADD COLUMN "urgent" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "ours_chore_agent" ADD COLUMN "at_once" integer DEFAULT 1 NOT NULL;--> statement-breakpoint
CREATE INDEX "ours_chore_leases" ON "ours_chore" USING btree ("agent_id") WHERE "ours_chore"."state" = 'leased';--> statement-breakpoint
CREATE UNIQUE INDEX "ours_chore_one_source" ON "ours_chore" USING btree (("subject"->>'source')) WHERE "ours_chore"."subject"->>'kind' = 'file';
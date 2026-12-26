ALTER TABLE "comment" ADD COLUMN "edited_at" timestamp with time zone;
--> statement-breakpoint
ALTER TABLE "idea_comment" ADD COLUMN "edited_at" timestamp with time zone;

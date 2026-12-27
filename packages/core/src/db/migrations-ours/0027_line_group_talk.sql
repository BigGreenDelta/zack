ALTER TABLE "ours_line_work" ADD COLUMN "add_to" uuid;--> statement-breakpoint
ALTER TABLE "ours_line_work" ADD COLUMN "own" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "ours_line_work" ADD COLUMN "resume" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "ours_line_work" ADD COLUMN "used" jsonb;
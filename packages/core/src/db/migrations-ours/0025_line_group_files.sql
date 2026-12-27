ALTER TABLE "ours_line_file" ADD COLUMN "source_id" uuid;--> statement-breakpoint
ALTER TABLE "ours_line_file" ADD COLUMN "work_id" uuid;--> statement-breakpoint
ALTER TABLE "ours_line_file" ADD CONSTRAINT "ours_line_file_source_id_ours_telegram_link_id_fk" FOREIGN KEY ("source_id") REFERENCES "public"."ours_telegram_link"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_line_file" ADD CONSTRAINT "ours_line_file_work_id_ours_line_work_id_fk" FOREIGN KEY ("work_id") REFERENCES "public"."ours_line_work"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ours_line_file_work" ON "ours_line_file" USING btree ("work_id");
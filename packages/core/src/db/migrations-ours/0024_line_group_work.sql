CREATE TABLE "ours_line_work" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"created_at" timestamp with time zone DEFAULT clock_timestamp() NOT NULL,
	"expires_at" timestamp with time zone DEFAULT clock_timestamp() + interval '24 hours' NOT NULL,
	"kind" text NOT NULL,
	"link_id" uuid NOT NULL,
	"from_link_id" uuid,
	"agent_id" uuid NOT NULL,
	"thread" text,
	"ref" text,
	"key" text NOT NULL,
	"input" jsonb,
	"answer" jsonb,
	"done_at" timestamp with time zone,
	CONSTRAINT "ours_line_work_source" CHECK ("ours_line_work"."kind" = 'job' or
      ("ours_line_work"."kind" = 'group' and "ours_line_work"."from_link_id" is not null and "ours_line_work"."ref" is not null)),
	CONSTRAINT "ours_line_work_content" CHECK (("ours_line_work"."done_at" is null and "ours_line_work"."input" is not null) or
      ("ours_line_work"."done_at" is not null and "ours_line_work"."input" is null and "ours_line_work"."answer" is null))
);
--> statement-breakpoint
ALTER TABLE "ours_line_work" ADD CONSTRAINT "ours_line_work_link_id_ours_telegram_link_id_fk" FOREIGN KEY ("link_id") REFERENCES "public"."ours_telegram_link"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_line_work" ADD CONSTRAINT "ours_line_work_from_link_id_ours_telegram_link_id_fk" FOREIGN KEY ("from_link_id") REFERENCES "public"."ours_telegram_link"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_line_work" ADD CONSTRAINT "ours_line_work_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "ours_line_work_key" ON "ours_line_work" USING btree ("link_id","key");--> statement-breakpoint
CREATE INDEX "ours_line_work_expiry" ON "ours_line_work" USING btree ("expires_at");--> statement-breakpoint
CREATE INDEX "ours_line_work_sender" ON "ours_line_work" USING btree ("from_link_id","created_at");--> statement-breakpoint
CREATE INDEX "ours_line_work_agent" ON "ours_line_work" USING btree ("agent_id","created_at");
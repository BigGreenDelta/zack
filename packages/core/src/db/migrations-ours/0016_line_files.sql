CREATE TABLE "ours_line_file" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"link_id" uuid NOT NULL,
	"agent_id" uuid NOT NULL,
	"direction" text NOT NULL,
	"ref" text NOT NULL,
	"part" text NOT NULL,
	"message_id" uuid,
	"name" text NOT NULL,
	"mime" text NOT NULL,
	"kind" text NOT NULL,
	"size" integer NOT NULL,
	"data" "bytea" NOT NULL,
	"caption" text DEFAULT '' NOT NULL,
	"forwarded" boolean DEFAULT false NOT NULL,
	"expires_at" timestamp with time zone NOT NULL,
	CONSTRAINT "ours_line_file_kind" CHECK ("ours_line_file"."kind" in ('photo', 'document')),
	CONSTRAINT "ours_line_file_size" CHECK ("ours_line_file"."size" = octet_length("ours_line_file"."data") and
        (("ours_line_file"."direction" = 'in' and "ours_line_file"."size" between 1 and 20971520) or
         ("ours_line_file"."direction" = 'out' and "ours_line_file"."size" between 1 and 52428800)))
);
--> statement-breakpoint
ALTER TABLE "ours_line_file" ADD CONSTRAINT "ours_line_file_link_id_ours_telegram_link_id_fk" FOREIGN KEY ("link_id") REFERENCES "public"."ours_telegram_link"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_line_file" ADD CONSTRAINT "ours_line_file_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_line_file" ADD CONSTRAINT "ours_line_file_message_id_relay_message_id_fk" FOREIGN KEY ("message_id") REFERENCES "public"."relay_message"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "ours_line_file_part" ON "ours_line_file" USING btree ("link_id","direction","ref","part");--> statement-breakpoint
CREATE INDEX "ours_line_file_message" ON "ours_line_file" USING btree ("message_id");--> statement-breakpoint
CREATE INDEX "ours_line_file_expiry" ON "ours_line_file" USING btree ("expires_at");
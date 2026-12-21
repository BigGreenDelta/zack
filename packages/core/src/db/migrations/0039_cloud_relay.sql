CREATE TABLE "relay_message" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"channel" text NOT NULL,
	"sender_id" uuid NOT NULL,
	"recipient_id" uuid,
	"task_id" uuid,
	"body" text NOT NULL,
	"reply_to_id" uuid,
	"metadata" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "relay_message_body" CHECK (char_length("relay_message"."body") between 1 and 4000)
);
--> statement-breakpoint
ALTER TABLE "relay_message" ADD CONSTRAINT "relay_message_sender_id_actor_id_fk" FOREIGN KEY ("sender_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "relay_message" ADD CONSTRAINT "relay_message_recipient_id_actor_id_fk" FOREIGN KEY ("recipient_id") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "relay_message" ADD CONSTRAINT "relay_message_task_id_task_id_fk" FOREIGN KEY ("task_id") REFERENCES "public"."task"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "relay_message_channel_created_at_index" ON "relay_message" USING btree ("channel","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "relay_message_recipient_id_created_at_index" ON "relay_message" USING btree ("recipient_id","created_at" DESC NULLS LAST);
CREATE TABLE "relay_unread" (
	"actor_id" uuid NOT NULL,
	"message_id" uuid NOT NULL,
	CONSTRAINT "relay_unread_actor_id_message_id_pk" PRIMARY KEY("actor_id","message_id")
);
--> statement-breakpoint
ALTER TABLE "relay_unread" ADD CONSTRAINT "relay_unread_actor_id_actor_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "relay_unread" ADD CONSTRAINT "relay_unread_message_id_relay_message_id_fk" FOREIGN KEY ("message_id") REFERENCES "public"."relay_message"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "relay_unread_message_id_index" ON "relay_unread" USING btree ("message_id");
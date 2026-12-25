CREATE TABLE "ours_line" (
	"id" uuid PRIMARY KEY DEFAULT '00000000-0000-4000-8000-000000000004' NOT NULL,
	"token_hash" text NOT NULL,
	"made_at" timestamp with time zone NOT NULL,
	"bot" text,
	"seen_at" timestamp with time zone,
	CONSTRAINT "ours_line_singleton" CHECK ("ours_line"."id" = '00000000-0000-4000-8000-000000000004'::uuid)
);
--> statement-breakpoint
CREATE TABLE "ours_line_agent" (
	"agent_id" uuid PRIMARY KEY NOT NULL,
	"first_at" timestamp with time zone NOT NULL,
	"place_at" timestamp with time zone NOT NULL,
	"place_id" uuid NOT NULL
);
--> statement-breakpoint
CREATE TABLE "ours_telegram_code" (
	"actor_id" uuid PRIMARY KEY NOT NULL,
	"code_hash" text NOT NULL,
	"time_zone" text,
	"expires_at" timestamp with time zone NOT NULL,
	CONSTRAINT "ours_telegram_code_code_hash_unique" UNIQUE("code_hash")
);
--> statement-breakpoint
CREATE TABLE "ours_telegram_link" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"linked_at" timestamp with time zone NOT NULL,
	"kind" text DEFAULT 'private' NOT NULL,
	"chat_id" text NOT NULL,
	"actor_id" uuid NOT NULL,
	"name" text NOT NULL,
	"username" text,
	"agent_id" uuid,
	"wake_from" text DEFAULT '08:00' NOT NULL,
	"wake_to" text DEFAULT '22:00' NOT NULL,
	"morning" text DEFAULT '08:30',
	"time_zone" text,
	"place_at" timestamp with time zone NOT NULL,
	"place_id" uuid NOT NULL
);
--> statement-breakpoint
ALTER TABLE "ours_line_agent" ADD CONSTRAINT "ours_line_agent_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_telegram_code" ADD CONSTRAINT "ours_telegram_code_actor_id_actor_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_telegram_link" ADD CONSTRAINT "ours_telegram_link_actor_id_actor_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."actor"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_telegram_link" ADD CONSTRAINT "ours_telegram_link_agent_id_actor_id_fk" FOREIGN KEY ("agent_id") REFERENCES "public"."actor"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "ours_telegram_link_chat" ON "ours_telegram_link" USING btree ("kind","chat_id");--> statement-breakpoint
CREATE UNIQUE INDEX "ours_telegram_link_actor" ON "ours_telegram_link" USING btree ("actor_id") WHERE "ours_telegram_link"."kind" = 'private';
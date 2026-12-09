ALTER TABLE "agent_signal" ADD COLUMN "hop" integer DEFAULT 0 NOT NULL;--> statement-breakpoint
ALTER TABLE "agent_signal" ADD COLUMN "machine" text;--> statement-breakpoint
ALTER TABLE "agent_signal" ADD COLUMN "connection_id" uuid;--> statement-breakpoint
ALTER TABLE "agent_signal" ADD COLUMN "at" timestamp with time zone DEFAULT now() NOT NULL;--> statement-breakpoint
ALTER TABLE "agent_signal" ADD COLUMN "key" text;
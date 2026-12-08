ALTER TYPE "public"."event_entity" ADD VALUE 'workspace_area';--> statement-breakpoint
CREATE TABLE "workspace_area" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"area" text NOT NULL,
	"enabled" boolean DEFAULT true NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "workspace_area_area_unique" UNIQUE("area")
);
--> statement-breakpoint
INSERT INTO "workspace_area" ("area", "enabled") VALUES
  ('time', true), ('ideas', true), ('asse', true), ('wiki', true), ('runner', true), ('slack', true),
  ('privat', false), ('meetings', false), ('hub', false), ('profile', false);

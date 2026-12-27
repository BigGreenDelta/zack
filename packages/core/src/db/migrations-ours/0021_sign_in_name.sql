CREATE TABLE "ours_sign_in_name" (
	"connection_id" uuid PRIMARY KEY NOT NULL,
	"name" text NOT NULL
);
--> statement-breakpoint
ALTER TABLE "ours_sign_in_name" ADD CONSTRAINT "ours_sign_in_name_connection_id_agent_connection_id_fk" FOREIGN KEY ("connection_id") REFERENCES "public"."agent_connection"("id") ON DELETE cascade ON UPDATE no action;
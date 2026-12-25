CREATE TABLE "ours_agent_rules" (
	"id" uuid PRIMARY KEY DEFAULT '00000000-0000-4000-8000-000000000003' NOT NULL,
	"text" text DEFAULT '' NOT NULL,
	CONSTRAINT "ours_agent_rules_singleton" CHECK ("ours_agent_rules"."id" = '00000000-0000-4000-8000-000000000003'::uuid),
	CONSTRAINT "ours_agent_rules_length" CHECK (char_length("ours_agent_rules"."text") <= 4000)
);

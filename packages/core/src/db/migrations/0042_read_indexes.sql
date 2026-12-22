-- Built inside the migration transaction, so writes to these tables wait while it runs: 1.3 seconds at 5,000 tasks, 50,000 events, 12,000 comments and 200 long transcripts. On a much larger database, run the CREATE statements with CONCURRENTLY, outside a transaction, before migrating; IF NOT EXISTS then skips them here.
CREATE INDEX IF NOT EXISTS "comment_body_trgm" ON "comment" USING gin (lower("body") gin_trgm_ops);--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "event_run_start_task" ON "event" USING btree (("after"->>'taskId')) WHERE "event"."op" = 'run.start';--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "relay_message_created_at_id_index" ON "relay_message" USING btree ("created_at" DESC NULLS LAST,"id" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "source_search_de" ON "source" USING gin (to_tsvector('german', ("title" || ' ' || "text"))) WHERE octet_length("source"."title") + coalesce(octet_length("source"."text"), 0) <= 250000;--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "source_search_simple" ON "source" USING gin (to_tsvector('simple', ("title" || ' ' || "text"))) WHERE octet_length("source"."title") + coalesce(octet_length("source"."text"), 0) <= 250000;--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "timeline_entry_search_de" ON "timeline_entry" USING gin (to_tsvector('german', ("title" || ' ' || coalesce("body", '')))) WHERE octet_length("timeline_entry"."title") + coalesce(octet_length("timeline_entry"."body"), 0) <= 250000;--> statement-breakpoint
CREATE INDEX IF NOT EXISTS "timeline_entry_search_simple" ON "timeline_entry" USING gin (to_tsvector('simple', ("title" || ' ' || coalesce("body", '')))) WHERE octet_length("timeline_entry"."title") + coalesce(octet_length("timeline_entry"."body"), 0) <= 250000;--> statement-breakpoint
DROP INDEX IF EXISTS "relay_message_recipient_id_created_at_index";--> statement-breakpoint
-- The visibility rules on history read as very expensive to the planner, so Postgres compiles them (JIT) for 100 ms and more to filter a few hundred rows in 10. New connections to this database skip that. A role that does not own the database keeps its setting.
DO $$ BEGIN
	EXECUTE format('ALTER DATABASE %I SET jit = off', current_database());
EXCEPTION WHEN insufficient_privilege THEN NULL;
END $$;

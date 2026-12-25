ALTER TABLE "ours_group_project" DROP CONSTRAINT "ours_group_project_level";--> statement-breakpoint
ALTER TABLE "ours_group_project" ADD CONSTRAINT "ours_group_project_level" CHECK ("ours_group_project"."level" in ('view', 'edit') or ("ours_group_project"."level" = 'none' and "ours_group_project"."group_id" = '00000000-0000-4000-8000-000000000005'::uuid) or ("ours_group_project"."level" = 'admin' and "ours_group_project"."group_id" <> '00000000-0000-4000-8000-000000000005'::uuid));--> statement-breakpoint
-- Everyone becomes a group of its own. A project where it has no level is
-- hidden, so from here on every project is, until somebody shares it.
UPDATE "ours_group" SET "name" = "name" || ' ' || left("id"::text, 4) WHERE lower("name") IN ('everyone', 'alle');--> statement-breakpoint
INSERT INTO "ours_group" ("id", "name") VALUES ('00000000-0000-4000-8000-000000000005', 'Everyone');--> statement-breakpoint
-- What was kept for people who now lose projects, as acl/loss.ts does it.
UPDATE "idempotency_key" SET "result" = '{"withheld": true}' WHERE "op" <> 'code.apply.batch' AND "actor_id" IN (SELECT a."id" FROM "actor" a JOIN "actor" p ON p."id" = coalesce(a."owner_id", a."id") WHERE p."role" <> 'owner');--> statement-breakpoint
DELETE FROM "agent_signal" WHERE "kind" = 'mention' AND "task_id" IS NULL AND "request_id" IS NULL AND "agent_id" IN (SELECT a."id" FROM "actor" a JOIN "actor" p ON p."id" = coalesce(a."owner_id", a."id") WHERE p."role" <> 'owner');

-- Russian as a language of the workspace. The check is the author's (his 0030).
ALTER TABLE "workspace_settings" DROP CONSTRAINT IF EXISTS "workspace_settings_language";--> statement-breakpoint
ALTER TABLE "workspace_settings" ADD CONSTRAINT "workspace_settings_language" CHECK ("workspace_settings"."default_language" in ('en', 'de', 'ru', 'auto'));

ALTER TABLE "ours_text_draft" DROP CONSTRAINT "ours_text_draft_target";--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD COLUMN "idea_id" uuid;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD COLUMN "contact_id" uuid;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD COLUMN "asset_id" uuid;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD COLUMN "routine_id" uuid;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_idea_id_idea_id_fk" FOREIGN KEY ("idea_id") REFERENCES "public"."idea"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_contact_id_crm_contact_id_fk" FOREIGN KEY ("contact_id") REFERENCES "public"."crm_contact"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_asset_id_asset_id_fk" FOREIGN KEY ("asset_id") REFERENCES "public"."asset"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_routine_id_routine_id_fk" FOREIGN KEY ("routine_id") REFERENCES "public"."routine"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_idea_id_unique" UNIQUE("idea_id");--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_contact_id_unique" UNIQUE("contact_id");--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_asset_id_unique" UNIQUE("asset_id");--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_routine_id_unique" UNIQUE("routine_id");--> statement-breakpoint
ALTER TABLE "ours_text_draft" ADD CONSTRAINT "ours_text_draft_target" CHECK (
      num_nonnulls("ours_text_draft"."doc_id", "ours_text_draft"."rules_id", "ours_text_draft"."task_id", "ours_text_draft"."idea_id", "ours_text_draft"."contact_id", "ours_text_draft"."asset_id", "ours_text_draft"."routine_id") = 1 and
      (("ours_text_draft"."kind" = 'page' and "ours_text_draft"."doc_id" is not null) or
       ("ours_text_draft"."kind" = 'rules' and "ours_text_draft"."rules_id" is not null) or
       ("ours_text_draft"."kind" = 'task' and "ours_text_draft"."task_id" is not null) or
       ("ours_text_draft"."kind" = 'idea' and "ours_text_draft"."idea_id" is not null) or
       ("ours_text_draft"."kind" = 'contact' and "ours_text_draft"."contact_id" is not null) or
       ("ours_text_draft"."kind" = 'asset' and "ours_text_draft"."asset_id" is not null) or
       ("ours_text_draft"."kind" = 'routine' and "ours_text_draft"."routine_id" is not null)));
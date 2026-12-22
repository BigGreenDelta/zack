ALTER TABLE "crm_contact" ADD COLUMN "next_task_id" uuid;--> statement-breakpoint
ALTER TABLE "crm_contact" ADD CONSTRAINT "crm_contact_next_task_id_task_id_fk" FOREIGN KEY ("next_task_id") REFERENCES "public"."task"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "crm_contact_next_task_id_index" ON "crm_contact" USING btree ("next_task_id");
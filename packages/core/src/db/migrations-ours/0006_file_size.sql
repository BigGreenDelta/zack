-- The author's limit is 10 MB. This number is maxFileSize in packages/core/src/file-limit.ts.
ALTER TABLE "file" DROP CONSTRAINT "file_size";--> statement-breakpoint
ALTER TABLE "file" ADD CONSTRAINT "file_size" CHECK ("size" = octet_length("data") and "size" <= 52428800);

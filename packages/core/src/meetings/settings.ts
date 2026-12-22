import { eq } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";

/**
 * Which rule a meeting not read yet follows. Without a calendar entry nobody
 * knows whether it is private (`meta.privacyUnknown`): the guest rule counts
 * where it is stricter, and the private rule asks instead of skipping, since
 * most such meetings were only started without an invitation.
 * `noCalendarEntry` is why such a meeting is asked about.
 */
export function ruleFor(
  meeting: Pick<typeof s.meeting.$inferSelect, "private" | "external" | "meta">,
  settings: Pick<
    typeof s.meetingSetting.$inferSelect,
    "externalRule" | "privateRule"
  >,
) {
  const guests = meeting.external ? settings.externalRule : "process";
  if (meeting.private && !meeting.meta.privacyUnknown)
    return { rule: settings.privateRule, noCalendarEntry: false };
  if (!meeting.private || guests !== "process")
    return { rule: guests, noCalendarEntry: false };
  return {
    rule: settings.privateRule === "skip" ? "ask" : settings.privateRule,
    noCalendarEntry: true,
  };
}

/** The meeting rules (one row, created with the defaults on first read). */
export async function meetingSettings(db: Db) {
  const [row] = await db
    .select()
    .from(s.meetingSetting)
    .where(eq(s.meetingSetting.id, s.meetingSettingId));
  if (row) return row;
  const [created] = await db
    .insert(s.meetingSetting)
    .values({})
    .onConflictDoNothing()
    .returning();
  return (
    created ??
    (
      await db
        .select()
        .from(s.meetingSetting)
        .where(eq(s.meetingSetting.id, s.meetingSettingId))
    )[0]
  );
}

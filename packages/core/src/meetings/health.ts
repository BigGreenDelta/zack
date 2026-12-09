import { type Language, t } from "@zack/i18n";
import { and, desc, eq, gte, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { liveMeeting, meetingVisible } from "./visibility.ts";

const day = 86_400_000;

const autoNotesKey = {
  google: "serverErrors.meetingAutoNotesGoogle",
  slack: "serverErrors.meetingAutoNotesSlack",
} as const;

export function autoNotesPathFor(
  provider: keyof typeof autoNotesKey,
  language: Language = "de",
) {
  return t(language, autoNotesKey[provider]);
}

/** Where note-taking is switched on by default, per platform (setup step). */
export const autoNotesPath = {
  google: autoNotesPathFor("google", "de"),
  slack: autoNotesPathFor("slack", "de"),
} as const;

/**
 * A pipeline with nothing to read looks like success. This says, in one
 * sentence, when meetings happen without transcript or notes, or when none
 * has arrived for longer than the team's usual rhythm. It counts only the
 * meetings the viewer may see: someone else's meeting's timing is theirs.
 */
export async function meetingHealth(
  db: Db,
  provider: keyof typeof autoNotesPath,
  connectedSince: string,
  now: Date,
  viewer: string,
  language: Language = "de",
): Promise<string | null> {
  const path = autoNotesPathFor(provider, language);
  const recent = await db
    .select({ state: s.meeting.state })
    .from(s.meeting)
    .where(
      and(
        eq(s.meeting.provider, provider),
        liveMeeting,
        meetingVisible(viewer),
        gte(
          s.meeting.startedAt,
          new Date(now.getTime() - 14 * day).toISOString(),
        ),
      ),
    );
  const empty = recent.filter((row) => row.state === "empty").length;
  if (recent.length >= 2 && empty === recent.length)
    return t(language, "serverErrors.meetingHealthEmpty", {
      count: empty,
      path,
    });

  const starts = (
    await db
      .select({ at: s.meeting.startedAt })
      .from(s.meeting)
      .where(
        and(
          eq(s.meeting.provider, provider),
          liveMeeting,
          meetingVisible(viewer),
          sql`${s.meeting.state} <> 'empty'`,
        ),
      )
      .orderBy(desc(s.meeting.startedAt))
      .limit(30)
  ).map((row) => Date.parse(row.at));
  const since = Math.max(Date.parse(connectedSince), starts[0] ?? 0);
  const quiet = (now.getTime() - since) / day;
  if (!starts.length)
    return quiet >= 3
      ? t(language, "serverErrors.meetingHealthNoneSinceConnect", {
          days: Math.floor(quiet),
          path,
        })
      : null;
  if (starts.length < 3) return null;
  const gaps = starts
    .slice(1)
    .map((at, index) => (starts[index] - at) / day)
    .sort((a, b) => a - b);
  const usual = gaps[Math.floor(gaps.length / 2)];
  if (quiet <= Math.max(2 * usual, 2)) return null;
  const rhythm =
    usual < 1.5
      ? t(language, "serverErrors.meetingHealthDaily")
      : t(language, "serverErrors.meetingHealthEveryDays", {
          days: Math.round(usual),
        });
  return t(language, "serverErrors.meetingHealthQuiet", {
    days: Math.floor(quiet),
    rhythm,
    path,
  });
}

import { and, desc, eq, gte, sql } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { liveMeeting, meetingVisible } from "./visibility.ts";

const day = 86_400_000;

/** Where note-taking is switched on by default, per platform (setup step). */
export const autoNotesPath = {
  google:
    "Admin-Konsole → Menü → Apps → Google Workspace → Google Meet → Meet-Videoeinstellungen: „Automatische Transkription“ und „Automatische Notizen“ auf an (Schritt 5)",
  slack:
    "in jedem Kanal mit Huddles: Kanalname → Einstellungen → „KI-Notizen für jedes Huddle automatisch starten“ (Schritt 4)",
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
): Promise<string | null> {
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
    return `${empty} Meetings ohne Transkript und Notizen: ${autoNotesPath[provider]}.`;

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
      ? `Seit der Verbindung vor ${Math.floor(quiet)} Tagen ist kein Meeting mit Text angekommen. Prüfe: ${autoNotesPath[provider]}.`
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
      ? "sonst fast täglich"
      : `sonst etwa alle ${Math.round(usual)} Tage`;
  return `Seit ${Math.floor(quiet)} Tagen kein Meeting angekommen, ${rhythm}. Prüfe: ${autoNotesPath[provider]}.`;
}

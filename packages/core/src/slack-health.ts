import { and, desc, sql } from "drizzle-orm";
import type { Db } from "./db/index.ts";
import { slackJob } from "./db/schema.ts";

export type SlackReceipt = {
  request: "events" | "interactions" | "commands";
  eventType: string | null;
  fields: string[];
  eventFields: string[];
  workspace: string | null;
};

type SlackHealth = {
  configured: boolean;
  workspace: string | null;
  lastEventAt: string | null;
  lastReplyAt: string | null;
  lastProblem:
    | (Omit<SlackReceipt, "workspace"> & {
        at: string;
        reason: string;
        message: string;
      })
    | null;
};

const advice = {
  unmapped_user:
    "Ein Slack-Konto ist keinem aktiven Zack-Mitglied zugeordnet. Die Person sollte sich in Zack mit derselben bestätigten E-Mail-Adresse wie in Slack anmelden.",
  ai_unavailable:
    "Zack konnte ohne KI-Konfiguration nicht antworten. Prüfe die KI-Konfiguration auf dem Zack-Server.",
  processing_failed:
    "Zack konnte eine Slack-Anfrage nicht verarbeiten. Prüfe die Slack-App-Konfiguration und versuche es erneut.",
  slack_auth:
    "Slack hat die Anmeldung der App abgelehnt. Prüfe den Bot-Token und installiere die Slack-App bei Bedarf erneut.",
  slack_permissions:
    "Slack hat den Zugriff verweigert. Prüfe die Berechtigungen der App und ob sie zum Kanal hinzugefügt wurde.",
  slack_unavailable:
    "Die Slack-API war vorübergehend nicht erreichbar. Prüfe den Slack-Status und versuche es erneut.",
  slack_api_failed:
    "Die Slack-API hat eine Aktion abgelehnt. Prüfe die App-Einstellungen in Slack und versuche es erneut.",
  area_disabled:
    "Slack ist in Zack ausgeschaltet. Aktiviere Slack unter Bereiche.",
  events_rate_limited:
    "Slack hat die Zustellung von Ereignissen gedrosselt. Prüfe das Ereignisvolumen in der Slack-App.",
  body_too_large:
    "Eine Slack-Anfrage war zu groß. Versuche es mit einer kürzeren Nachricht oder weniger Anhängen.",
} as const;

export async function readSlackHealth(db: Db): Promise<SlackHealth> {
  const configured = !!(
    process.env.SLACK_BOT_TOKEN && process.env.SLACK_SIGNING_SECRET
  );
  const receipt = sql<SlackReceipt>`${slackJob.state}->'slackReceipt'`;
  const workspace = sql<string | null>`${receipt}->>'workspace'`;
  const [lastWorkspace] = await db
    .select({ workspace })
    .from(slackJob)
    .where(sql`${workspace} is not null`)
    .orderBy(desc(slackJob.createdAt))
    .limit(1);
  const team = process.env.SLACK_TEAM_ID || lastWorkspace?.workspace || null;
  const scope = team
    ? sql`(${workspace} = ${team} or ${workspace} is null)`
    : undefined;
  const replyAt = sql<string>`${slackJob.state}->>'slackReplyAt'`;
  const reason = sql<string>`${slackJob.state}->'slackProblem'->>'reason'`;
  const problemAt = sql<string>`${slackJob.state}->'slackProblem'->>'at'`;
  const [[event], [reply], [problem]] = await Promise.all([
    db
      .select({ at: slackJob.createdAt })
      .from(slackJob)
      .where(and(scope, sql`${receipt}->>'request' = 'events'`))
      .orderBy(desc(slackJob.createdAt))
      .limit(1),
    db
      .select({ at: replyAt })
      .from(slackJob)
      .where(and(scope, sql`${replyAt} is not null`))
      .orderBy(desc(replyAt))
      .limit(1),
    db
      .select({ receipt, reason, at: problemAt })
      .from(slackJob)
      .where(and(scope, sql`${problemAt} is not null`))
      .orderBy(desc(problemAt))
      .limit(1),
  ]);
  return {
    configured,
    workspace: configured ? team : null,
    lastEventAt: event?.at ?? null,
    lastReplyAt: reply?.at ?? null,
    lastProblem: problem
      ? {
          at: problem.at,
          request: problem.receipt.request,
          eventType: problem.receipt.eventType,
          reason: problem.reason,
          fields: problem.receipt.fields,
          eventFields: problem.receipt.eventFields,
          message:
            advice[problem.reason as keyof typeof advice] ??
            "Zack hat eine Slack-Anfrage mit unerwarteten Feldern übersprungen. Prüfe die Ereignisse und Einstellungen der Slack-App.",
        }
      : null,
  };
}

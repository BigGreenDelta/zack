import { and, eq, gt, inArray, or, sql } from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { OpContext } from "./define.ts";
import { workerTtl } from "./handoff-work.ts";
import { connectionAudience, liveConnection } from "./key-destinations.ts";

export async function connectionWakeStatus(ctx: OpContext, id?: string) {
  const rows = await ctx.db
    .select({
      id: s.agentConnection.id,
      worker: { state: s.worker.state, version: s.worker.version },
      client: s.oauthClient.name,
      software: s.oauthClient.softwareId,
      version: s.oauthClient.softwareVersion,
      hooks: s.agentConnection.hooks,
      enabled: sql<boolean>`${s.agentConnection.wakeEnabled} and ${s.actor.wakeEnabled}`,
    })
    .from(s.agentConnection)
    .innerJoin(s.actor, eq(s.actor.id, s.agentConnection.agentId))
    .innerJoin(
      s.oauthClient,
      eq(s.oauthClient.clientId, s.agentConnection.clientId),
    )
    .leftJoin(
      s.worker,
      and(
        eq(s.worker.agentId, s.agentConnection.agentId),
        sql`${s.worker.id}::text = ${s.agentConnection.hooks}->>'workerId'`,
        or(
          eq(s.worker.state, "paused"),
          and(
            eq(s.worker.state, "ready"),
            gt(s.worker.lastSeen, new Date(+ctx.now - workerTtl).toISOString()),
          ),
        ),
      ),
    )
    .where(
      and(
        connectionAudience(ctx),
        liveConnection(ctx.now),
        id ? eq(s.agentConnection.id, id) : undefined,
        inArray(s.oauthClient.softwareId, ["zack-pair", "zack-cli"]),
      ),
    );
  return new Map(
    rows
      .filter(
        (row) =>
          row.software === "zack-cli" ||
          Object.keys(row.hooks).length ||
          (ctx.connectionId === row.id && ctx.via === "cli"),
      )
      .map((row) => {
        const { worker } = row;
        const outdated =
          !!ctx.distributionVersion &&
          (row.hooks.wakeCheck?.version ?? row.version) !==
            ctx.distributionVersion &&
          worker?.version !== ctx.distributionVersion;
        let reason = "active";
        if (!row.enabled || worker?.state === "paused") reason = "paused";
        else if (row.hooks.wakeCheck?.refreshFailed) reason = "refresh_failed";
        else if (outdated) reason = "cli_outdated";
        else if (!worker && !row.hooks.wakeCheck?.runnerExpected)
          reason = "listener";
        else if (Object.values(row.hooks).includes("review"))
          reason = "hooks_untrusted";
        else if (!worker) reason = "runner_stopped";
        else if (!Object.values(row.hooks).includes("ready"))
          reason = "hooks_missing";
        else if (
          row.hooks.wakeCheck?.daemon === false &&
          row.hooks.codex === "ready"
        )
          reason = "codex_daemon_stopped";
        return [row.id, { client: row.client, reason }] as const;
      }),
  );
}

import { and, eq, inArray, sql } from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { OpContext } from "./define.ts";
import { workerTtl } from "./handoff-work.ts";
import { connectionAudience, machineName } from "./key-destinations.ts";

export async function connectionWakeStatus(ctx: OpContext, id?: string) {
  const rows = await ctx.db
    .select({
      id: s.agentConnection.id,
      agentId: s.agentConnection.agentId,
      client: s.oauthClient.name,
      version: s.oauthClient.softwareVersion,
      hooks: s.agentConnection.hooks,
      machine: sql<
        string | null
      >`${s.oauthClient.metadata}->'wake'->>'machine'`,
      expected: sql<boolean>`coalesce(${s.oauthClient.metadata}->'wake'->>'runnerExpected'='true',false)`,
      daemonStopped: sql<boolean>`${s.oauthClient.metadata}->'wake'->>'daemon'='false'`,
      enabled: sql<boolean>`${s.agentConnection.wakeEnabled} and ${s.actor.wakeEnabled}`,
    })
    .from(s.agentConnection)
    .innerJoin(s.actor, eq(s.actor.id, s.agentConnection.agentId))
    .innerJoin(
      s.oauthClient,
      eq(s.oauthClient.clientId, s.agentConnection.clientId),
    )
    .where(
      and(
        connectionAudience(ctx),
        id ? eq(s.agentConnection.id, id) : undefined,
        inArray(s.oauthClient.softwareId, ["zack-pair", "zack-cli"]),
      ),
    );
  const workers = rows.length
    ? await ctx.db
        .select({
          agentId: s.worker.agentId,
          machine: s.worker.machine,
          state: s.worker.state,
          lastSeen: s.worker.lastSeen,
          version: s.worker.version,
        })
        .from(s.worker)
        .where(
          inArray(
            s.worker.agentId,
            rows.map((r) => r.agentId),
          ),
        )
    : [];
  return new Map(
    rows.map((row) => {
      const machine = row.machine ?? machineName(row.client, true);
      const worker = workers.find(
        (w) =>
          w.agentId === row.agentId &&
          w.machine.toLowerCase() === machine?.toLowerCase() &&
          w.state === "ready" &&
          Date.parse(w.lastSeen) > +ctx.now - workerTtl,
      );
      const outdated =
        !!ctx.distributionVersion &&
        row.version !== ctx.distributionVersion &&
        worker?.version !== ctx.distributionVersion;
      const runnerMissing = row.enabled && !worker && row.expected;
      let reason = "active";
      if (!row.enabled) reason = "paused";
      else if (outdated) reason = "cli_outdated";
      else if (!worker && !row.expected) reason = "listener";
      else if (Object.values(row.hooks).includes("review"))
        reason = "hooks_untrusted";
      else if (!worker) reason = "runner_stopped";
      else if (row.daemonStopped && row.hooks.codex)
        reason = "codex_daemon_stopped";
      return [row.id, { reason, outdated, runnerMissing }] as const;
    }),
  );
}

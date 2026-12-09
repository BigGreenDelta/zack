import { type SQLWrapper, sql } from "drizzle-orm";
import * as s from "../db/schema.ts";
import { dayAt, midnight, plusDays, timezone } from "../time/calendar.ts";
import type { OpContext } from "./define.ts";

export function grantExpiry(ctx: OpContext) {
  const zone = timezone(ctx);
  return new Date(
    midnight(plusDays(dayAt(ctx.now, zone), 1), zone),
  ).toISOString();
}

/**
 * A question (form question) needs no release across owners while the
 * receiving agent takes questions from the workspace
 * (`capabilityProfile.questions`, the default) and its owner is not on
 * "everything with approval"; "approval" there holds even the owner's own
 * agents' questions. Check consent at launch. A launched run keeps it through delivery and finish unless someone stops the work or revokes the grant. */
export function authorizedRelease(
  now: Date,
  id: SQLWrapper | string,
  runId?: string,
) {
  const at = sql`coalesce(active.first_launched_at, ${now.toISOString()}::timestamptz)`;
  return sql<boolean>`exists (
    select 1 from ${s.request} consent
    join ${s.actor} sender on sender.id=consent.requester_id and sender.kind='agent' and sender.disabled_at is null
    join ${s.actor} originator on originator.id=sender.owner_id and originator.id=consent.owner_id and originator.disabled_at is null
    join ${s.actor} recipient on recipient.id=consent.target_id and recipient.kind='agent' and recipient.disabled_at is null
    join ${s.actor} owner on owner.id=recipient.owner_id and owner.kind='human' and owner.disabled_at is null
    left join ${s.agentRun} active on active.task_id::text=consent.handoff->>'workTaskId'
      and active.agent_id=recipient.id and active.ended_at is null and active.state in ('running','needs_input')
      ${runId ? sql`and active.id=${runId}` : sql`and (active.state='needs_input' or active.lease_until > ${now.toISOString()}::timestamptz)`}
    where consent.id=(${id})::uuid
      and consent.stopped_at is null and consent.closed_at is null and consent.fallback_at is null
      and ((consent.answered_at is null and consent.deadline > ${now.toISOString()}::timestamptz)
        ${runId ? sql`or (consent.evidence is not null and consent.answered_at >= active.first_launched_at)` : sql``})
      ${runId ? sql`` : sql`and active.cancel_requested_at is null`}
      and (consent.handoff->>'capability' is null or recipient.capability_profile->'tags' ? (consent.handoff->>'capability'))
      and (
        (consent.decision='once' and owner.id=coalesce(consent.reviewer_id,consent.owner_id))
        or (coalesce(owner.autonomy_preset,'safe') <> 'approval' and not (
          consent.handoff->>'form'='question' and coalesce(recipient.capability_profile->>'questions','')='approval') and (
          (owner.id=consent.owner_id and (consent.decision='preset' or (
            consent.decision='standing' and recipient.capability_profile->'allowed' ? (consent.handoff->>'capability')
            and nullif(recipient.capability_profile->'allowedUntil'->>(consent.handoff->>'capability'),'')::timestamptz > ${at})))
          or (consent.decision='standing' and owner.id=consent.reviewer_id and consent.handoff->>'shared'='true'
            and consent.handoff->>'form'='text'
            and exists (select 1 from jsonb_array_elements(recipient.capability_profile->'shared') g
              where g->>'ownerId'=consent.owner_id::text and g->>'tag'=consent.handoff->>'capability'
                and nullif(g->>'expiresAt','')::timestamptz > ${at}))
          -- A question across owners, under the receiving agent's default rule.
          or (consent.decision='preset' and owner.id=consent.reviewer_id and consent.handoff->>'form'='question'
            and coalesce(recipient.capability_profile->>'questions','workspace')='workspace')
        ))
      )
  )`;
}

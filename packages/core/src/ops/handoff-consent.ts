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

/** Re-read both owners and the exact grant for every release, including a queued run. */
export function authorizedRelease(now: Date, id: SQLWrapper | string) {
  return sql<boolean>`exists (
    select 1 from ${s.request} consent
    join ${s.actor} sender on sender.id=consent.requester_id and sender.kind='agent' and sender.disabled_at is null
    join ${s.actor} originator on originator.id=sender.owner_id and originator.id=consent.owner_id and originator.disabled_at is null
    join ${s.actor} recipient on recipient.id=consent.target_id and recipient.kind='agent' and recipient.disabled_at is null
    join ${s.actor} owner on owner.id=recipient.owner_id and owner.kind='human' and owner.disabled_at is null
    where consent.id=(${id})::uuid
      and (consent.handoff->>'capability' is null or recipient.capability_profile->'tags' ? (consent.handoff->>'capability'))
      and (
        (consent.decision='once' and owner.id=coalesce(consent.reviewer_id,consent.owner_id))
        or (coalesce(owner.autonomy_preset,'safe') <> 'approval' and (
          (owner.id=consent.owner_id and (consent.decision='preset' or (
            consent.decision='standing' and recipient.capability_profile->'allowed' ? (consent.handoff->>'capability')
            and recipient.capability_profile->'allowedUntil'->>(consent.handoff->>'capability') > ${now.toISOString()})))
          or (consent.decision='standing' and owner.id=consent.reviewer_id and consent.handoff->>'shared'='true'
            and consent.handoff->>'form'='text'
            and exists (select 1 from jsonb_array_elements(recipient.capability_profile->'shared') g
              where g->>'ownerId'=consent.owner_id::text and g->>'tag'=consent.handoff->>'capability'
                and g->>'expiresAt' > ${now.toISOString()}))
        ))
      )
  )`;
}

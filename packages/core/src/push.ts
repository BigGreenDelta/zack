import { createECDH, createHash } from "node:crypto";
import { and, count, eq, isNull, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import { sendNotification, WebPushError } from "web-push";
import { readAreas } from "./areas.ts";
import { visibleInboxAreas, visibleInboxItems } from "./db/inbox.ts";
import type { Db } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { inboxRoleSql } from "./ops/records.ts";

const badgeCreator = alias(s.actor, "badge_creator");
const badgeAssignee = alias(s.actor, "badge_assignee");

type Subscription = typeof s.pushSubscription.$inferSelect;
type Message = { title: string; body: string; path: string; tag: string };

export type PushService = {
  publicKey: string;
  origin: string;
  send: (
    subscription: Subscription,
    payload: string,
    topic: string,
  ) => Promise<number>;
};

// Only browser-operated relays may receive requests from this server.
export function isPushEndpoint(value: string) {
  const url = URL.parse(value);
  return Boolean(
    url &&
      url.protocol === "https:" &&
      url.href === value &&
      !url.port &&
      !url.username &&
      !url.password &&
      !url.hash &&
      ([
        "fcm.googleapis.com",
        "updates.push.services.mozilla.com",
        "web.push.apple.com",
      ].includes(url.hostname) ||
        /^[a-z0-9-]+\.notify\.windows\.com$/.test(url.hostname)),
  );
}

export function endpointFingerprint(endpoint: string) {
  return createHash("sha256").update(endpoint).digest("hex");
}

function configurePush(): PushService | undefined {
  const {
    VAPID_PUBLIC_KEY: publicKey,
    VAPID_PRIVATE_KEY: privateKey,
    VAPID_SUBJECT: subject,
    BETTER_AUTH_URL,
  } = process.env;
  const origin = URL.parse(BETTER_AUTH_URL ?? "")?.origin;
  if (!publicKey || !privateKey || !subject || !origin || origin === "null")
    return;
  try {
    const key = createECDH("prime256v1");
    key.setPrivateKey(Buffer.from(privateKey, "base64url"));
    if (key.getPublicKey().toString("base64url") !== publicKey) return;
    if (!/^(mailto:.+@.+|https:\/\/.+)$/.test(subject)) return;
    const vapidDetails = { publicKey, privateKey, subject };
    return {
      publicKey,
      origin,
      async send(subscription, payload, topic) {
        try {
          const result = await sendNotification(
            {
              endpoint: subscription.endpoint,
              keys: { p256dh: subscription.p256dh, auth: subscription.auth },
            },
            payload,
            {
              vapidDetails,
              TTL: 86_400,
              urgency: "normal",
              topic,
              timeout: 5000,
            },
          );
          return result.statusCode;
        } catch (error) {
          if (error instanceof WebPushError) return error.statusCode;
          throw error;
        }
      },
    };
  } catch {
    return;
  }
}

export const configuredPush = configurePush();

async function deliver(
  db: Db,
  push: PushService,
  subscription: Subscription,
  payload: string,
  topic: string,
) {
  try {
    if (!isPushEndpoint(subscription.endpoint)) return;
    const status = await push.send(subscription, payload, topic);
    if (status === 404 || status === 410) {
      // A stale response must not delete a replacement registered while sending.
      await db
        .delete(s.pushSubscription)
        .where(
          and(
            eq(s.pushSubscription.id, subscription.id),
            eq(s.pushSubscription.p256dh, subscription.p256dh),
            eq(s.pushSubscription.auth, subscription.auth),
          ),
        );
    } else if (status < 200 || status >= 300) {
      console.warn("Zack push relay rejected a notification.", status);
    }
  } catch {
    // Relay errors may contain signed request details. Keep them out of logs.
    console.warn("Zack could not deliver a push notification.");
  }
}

export async function sendPush(
  db: Db,
  push: PushService,
  actorId: string,
  message: Message,
  deviceId?: string,
) {
  const devices = await db
    .select({ subscription: s.pushSubscription })
    .from(s.pushSubscription)
    .innerJoin(s.actor, eq(s.actor.id, s.pushSubscription.actorId))
    .where(
      and(
        eq(s.actor.id, actorId),
        isNull(s.actor.disabledAt),
        deviceId ? eq(s.pushSubscription.id, deviceId) : undefined,
      ),
    );
  if (!devices.length) return;

  const [{ unread }] = await db
    .select({ unread: count() })
    .from(s.inboxItem)
    .leftJoin(s.task, eq(s.task.id, s.inboxItem.taskId))
    .leftJoin(badgeCreator, eq(badgeCreator.id, s.task.creatorId))
    .leftJoin(badgeAssignee, eq(badgeAssignee.id, s.task.assigneeId))
    .leftJoin(s.comment, eq(s.comment.id, s.inboxItem.commentId))
    .where(
      and(
        eq(s.inboxItem.actorId, actorId),
        isNull(s.inboxItem.clearedAt),
        // The badge counts what waits for this person; records do not.
        sql`${inboxRoleSql(s.inboxItem.kind, s.task, badgeCreator, badgeAssignee)} = 'blocker'`,
        visibleInboxItems(),
        visibleInboxAreas(await readAreas(db)),
      ),
    );
  const payload = JSON.stringify({
    web_push: 8030,
    notification: {
      title: message.title,
      body: message.body,
      tag: message.tag,
      navigate: new URL(message.path, push.origin).href,
      icon: "/icons/icon-192.png",
      lang: "de",
      app_badge: String(unread),
    },
  });
  const topic = createHash("sha256")
    .update(message.tag)
    .digest("base64url")
    .slice(0, 32);
  await Promise.all(
    devices.map(({ subscription }) =>
      deliver(db, push, subscription, payload, topic),
    ),
  );
}

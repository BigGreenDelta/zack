import { createECDH, createHash } from "node:crypto";
import type { Language } from "@zack/i18n";
import { and, eq, isNull } from "drizzle-orm";
import { sendNotification, WebPushError } from "web-push";
import { mayPush, readFor } from "./acl/recipients.ts";
import type { Db } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { languageOfActor } from "./language.ts";
import { pageAddress } from "./page-addresses.ts";

type Subscription = typeof s.pushSubscription.$inferSelect;
type Urgency = "normal" | "high";
type Message = { title: string; body: string; path: string; tag: string };

export type PushService = {
  publicKey: string;
  origin: string;
  send: (
    subscription: Subscription,
    payload: string,
    topic: string,
    urgency: Urgency,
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
      async send(subscription, payload, topic, urgency) {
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
              urgency,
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

// Keep the live binding for consumers that read it at operation time.
let lastConfig: (string | undefined)[] = [];
export let configuredPush: PushService | undefined;
export function getConfiguredPush() {
  const values = [
    process.env.VAPID_PUBLIC_KEY,
    process.env.VAPID_PRIVATE_KEY,
    process.env.VAPID_SUBJECT,
    process.env.BETTER_AUTH_URL,
  ];
  if (values.some((value, i) => value !== lastConfig[i])) {
    lastConfig = values;
    configuredPush = configurePush();
  }
  return configuredPush;
}
getConfiguredPush();

const health = {
  sentCount: 0,
  failedCount: 0,
  lastErrorAt: null as string | null,
  lastStatus: null as number | null,
};
export function getPushHealth() {
  return { configured: !!getConfiguredPush(), ...health };
}

async function deliver(
  db: Db,
  push: PushService,
  subscription: Subscription,
  payload: string,
  topic: string,
  urgency: Urgency,
) {
  if (!isPushEndpoint(subscription.endpoint)) return;
  // Count final device deliveries, not attempts. Never log the exception:
  // web-push errors can contain signed headers and subscription credentials.
  const attempt = async () => {
    try {
      return await push.send(subscription, payload, topic, urgency);
    } catch {
      return null;
    }
  };
  let status = await attempt();
  if (status === null || (status >= 500 && status < 600)) {
    await new Promise((resolve) => setTimeout(resolve, 500));
    status = await attempt();
  }
  health.lastStatus = status;
  if (status !== null && status >= 200 && status < 300) {
    health.sentCount++;
    return;
  }
  health.failedCount++;
  health.lastErrorAt = new Date().toISOString();
  try {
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
    } else {
      console.warn("Zack push relay rejected a notification.", status);
    }
  } catch {
    console.warn("Zack could not remove a stale push subscription.");
  }
}

export async function sendPush(
  db: Db,
  push: PushService,
  actorId: string,
  /** The text, or a function that words it in the recipient's language. */
  message: Message | ((language: Language) => Message),
  deviceId?: string,
) {
  const devices = await db
    .select({ subscription: s.pushSubscription })
    .from(s.pushSubscription)
    .innerJoin(s.actor, eq(s.actor.id, s.pushSubscription.actorId))
    .where(
      and(
        eq(s.actor.id, actorId),
        eq(s.actor.kind, "human"),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
        deviceId ? eq(s.pushSubscription.id, deviceId) : undefined,
      ),
    );
  if (!devices.length) return;

  const [person] = await db
    .select()
    .from(s.actor)
    .where(eq(s.actor.id, actorId));
  if (!person) return;
  const language = await languageOfActor(db, person);
  const text = typeof message === "function" ? message(language) : message;
  if (!(await mayPush(db, actorId, text.tag))) return;
  // The badge is the number of cards in the pile (inbox-cards.ts), the same
  // waiting cards the listing slices, without reading a record row. Loaded
  // lazily: the listing lives with the operations, which send pushes.
  const { countWaitingInbox } = await import("./ops/collaboration.ts");
  const unread = await readFor(db, actorId, (db) =>
    countWaitingInbox({ db, actor: person, now: new Date() }),
  );
  const payload = JSON.stringify({
    web_push: 8030,
    notification: {
      title: text.title,
      body: text.body,
      tag: text.tag,
      navigate: new URL(pageAddress(text.path), push.origin).href,
      icon: "/icons/icon-192.png",
      lang: language,
      app_badge: String(unread),
    },
  });
  const urgency = /^(zack-task-|zack-request-|zack-relay-)/.test(text.tag)
    ? "high"
    : "normal";
  const topic = createHash("sha256")
    .update(text.tag)
    .digest("base64url")
    .slice(0, 32);
  await Promise.all(
    devices.map(({ subscription }) =>
      deliver(db, push, subscription, payload, topic, urgency),
    ),
  );
}

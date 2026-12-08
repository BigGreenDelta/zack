import { type Db, type Mailer, recipientLanguage } from "@zack/core";
import { invitationMail, type Mail, signInMail } from "../mail/render";

const development = process.env.NODE_ENV !== "production";

/** The public origin mails link to and load their images from. */
export function mailOrigin() {
  return new URL(
    process.env.BETTER_AUTH_URL ??
      (development ? "http://localhost:4310" : "http://invalid"),
  ).origin;
}

export class MailError extends Error {}

/**
 * Sends one mail through Resend. In development without a key the mail is
 * written to the console instead, links and codes included.
 */
async function deliver(to: string, mail: Mail, idempotencyKey?: string) {
  const key = process.env.RESEND_API_KEY;
  const from = process.env.RESEND_FROM;
  if (!key && development) {
    console.info(`Zack mail to ${to}: ${mail.subject}\n${mail.text}`);
    return;
  }
  if (!key || !from)
    throw new MailError("E-Mail-Versand ist nicht eingerichtet.");
  const response = await fetch("https://api.resend.com/emails", {
    method: "POST",
    headers: {
      authorization: `Bearer ${key}`,
      "content-type": "application/json",
      ...(idempotencyKey ? { "idempotency-key": idempotencyKey } : {}),
    },
    body: JSON.stringify({
      from,
      to: [to],
      subject: mail.subject,
      html: mail.html,
      text: mail.text,
    }),
    signal: AbortSignal.timeout(10_000),
  }).catch(() => null);
  if (!response?.ok)
    throw new MailError("Die E-Mail konnte nicht gesendet werden.");
}

/** The sign-in mail: link and code, or the code alone for the desktop app. */
export async function sendSignIn(
  db: Db,
  input: { to: string; code: string; url?: string },
) {
  const lang = await recipientLanguage(db, input.to);
  await deliver(
    input.to,
    await signInMail({ lang, origin: mailOrigin(), ...input }),
  );
}

export function webMailer(): Mailer {
  return {
    async invitation({ to, language, inviter, token, idempotencyKey }) {
      const origin = mailOrigin();
      await deliver(
        to,
        await invitationMail({
          lang: language,
          origin,
          inviter,
          url: `${origin}/willkommen?token=${token}`,
        }),
        idempotencyKey,
      );
    },
  };
}

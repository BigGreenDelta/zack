import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createTransport } from "nodemailer";
import type { Mail } from "../mail/render";
import { MailError } from "./mail.server";

type Smtp = {
  host: string;
  port: number;
  from: string;
  /** The sender's domain, for the Message-ID. */
  domain: string;
  /** Null for a relay that takes mail without a login. */
  login: { user: string; pass: string } | null;
};

/** SMTP_HOST turns SMTP on; from then on Resend is not used. */
export const smtpChosen = () => !!process.env.SMTP_HOST?.trim();

/** The settings as the server's environment has them now, or what is wrong with them. */
function settings(): Smtp | string {
  const env = process.env;
  const port = Number(env.SMTP_PORT?.trim() || 587);
  if (!Number.isInteger(port) || port < 1 || port > 65_535)
    return "SMTP_PORT must be a port number.";
  const from = env.SMTP_FROM?.trim() ?? "";
  const domain = /[^\s@<]@([^\s@<>]+)>?$/.exec(from)?.[1];
  if (!domain)
    return "SMTP_FROM must be the sender's address, for example Zack <zack@example.com>.";
  let pass = env.SMTP_PASSWORD ?? "";
  if (env.SMTP_PASSWORD_FILE)
    try {
      // Editors and `echo` end the file with a line break that is not part of it.
      pass = readFileSync(env.SMTP_PASSWORD_FILE, "utf8").replace(/\r?\n$/, "");
    } catch (error) {
      const { code } = error as NodeJS.ErrnoException;
      return `SMTP_PASSWORD_FILE cannot be read (${code}).`;
    }
  const user = env.SMTP_USER?.trim() ?? "";
  if (!!user !== !!pass)
    return "SMTP_USER and SMTP_PASSWORD (or SMTP_PASSWORD_FILE) belong together: set both or neither.";
  return {
    host: env.SMTP_HOST?.trim() ?? "",
    port,
    from,
    domain,
    login: user ? { user, pass } : null,
  };
}

/** What keeps this server from sending mail, over SMTP or Resend; null when it is set up. */
export function mailSetupProblem() {
  if (smtpChosen()) {
    const smtp = settings();
    return typeof smtp === "string" ? smtp : null;
  }
  return process.env.RESEND_API_KEY && process.env.RESEND_FROM
    ? null
    : "set SMTP_HOST and SMTP_FROM, or RESEND_API_KEY and RESEND_FROM.";
}

const loopback = (host: string) =>
  host === "localhost" || host === "::1" || /^127(?:\.\d{1,3}){3}$/.test(host);

const hints: Record<string, string> = {
  EAUTH: "the login failed, check SMTP_USER and the password",
  ETLS: "no encrypted connection, and Zack does not send without one",
  EABORT: "no result within 10 seconds",
};

/** The failure in one line for the log, without the password, code or link token a server may echo. */
function reason(error: unknown, login: Smtp["login"], mail: Mail) {
  const { code = "", message = "" } = error as { code?: string } & Error;
  let text = message;
  if (login)
    for (const secret of [
      login.pass,
      Buffer.from(login.pass).toString("base64"),
      Buffer.from(`\0${login.user}\0${login.pass}`).toString("base64"),
    ])
      text = text.replaceAll(secret, "[password]");
  for (const secret of mail.text.match(/(?<=token=)[\w-]+|\d{6}/g) ?? [])
    text = text.replaceAll(secret, "[code]");
  text = text.replace(/\s+/g, " ").trim();
  return hints[code] ? `${hints[code]} (${text})` : text;
}

/**
 * Sends one mail over SMTP. Port 465 speaks TLS from the start; on any other
 * port the server must offer STARTTLS before the login and the mail go out,
 * except on this machine itself. Certificates are always checked.
 */
export async function sendOverSmtp(
  to: string,
  mail: Mail,
  idempotencyKey?: string,
) {
  const smtp = settings();
  if (typeof smtp === "string") {
    console.error(`Zack cannot send mail: ${smtp}`);
    throw new MailError(
      "ZACK_MAIL_NOT_CONFIGURED",
      // i18n-ignore: stable agent or HTTP protocol text
      "Email sending is not set up.",
    );
  }
  const { host, port, from, domain, login } = smtp;
  try {
    await createTransport({
      // nodemailer asks DNS even for localhost, and the answer could be another
      // machine, which would then get the mail without encryption.
      host: host === "localhost" ? "127.0.0.1" : host,
      port,
      secure: port === 465,
      requireTLS: !loopback(host),
      tls: {
        rejectUnauthorized: true,
        ...(host === "localhost" ? { servername: host } : {}),
      },
      // Without forceAuth a server that offers no login would get the mail anyway.
      ...(login ? { auth: login, forceAuth: true } : {}),
    }).sendMail({
      from,
      to: { name: "", address: to },
      subject: mail.subject,
      html: mail.html,
      text: mail.text,
      // SMTP has no idempotency key: a mail sent twice is delivered twice. The
      // same Message-ID lets a mailbox that looks for duplicates drop the
      // second copy, but no server has to, so this is weaker than Resend's key.
      ...(idempotencyKey
        ? {
            messageId: `<${createHash("sha256").update(idempotencyKey).digest("hex").slice(0, 32)}@${domain}>`,
          }
        : {}),
      signal: AbortSignal.timeout(10_000),
    });
  } catch (error) {
    console.error(
      `Zack could not send a mail through ${host}:${port}: ${reason(error, login, mail)}`,
    );
    throw new MailError(
      "ZACK_MAIL_DELIVERY_FAILED",
      // i18n-ignore: stable agent or HTTP protocol text
      "The email could not be sent.",
    );
  }
}

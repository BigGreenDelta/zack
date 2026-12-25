import { execFileSync } from "node:child_process";
import dns from "node:dns";
import { mkdtempSync, writeFileSync } from "node:fs";
import { type AddressInfo, createServer, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import tls from "node:tls";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

// The real templates render React, whose production build has no JSX dev runtime.
vi.mock("../mail/render", () => ({
  invitationMail: async (input: { url: string }) => ({
    subject: "Invitation",
    html: `<a href="${input.url}">Join</a>`,
    text: input.url,
  }),
}));

vi.stubEnv("NODE_ENV", "production");
const { webMailer } = await import("./mail.server");
const { mailSetupProblem, sendOverSmtp } = await import("./smtp.server");
vi.unstubAllEnvs();

const host = "mail.example.test";
const user = "zack@example.test";
const password = "invented-pass-1";
let pem = "";

beforeAll(() => {
  // Key and certificate on stdout: neither touches the disk.
  pem = execFileSync(
    "openssl",
    [
      ..."req -x509 -newkey rsa:2048 -nodes -days 2 -keyout -".split(" "),
      "-subj",
      `/CN=${host}`,
      "-addext",
      `subjectAltName=DNS:${host},DNS:localhost`,
    ],
    { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
  );
  // The mail host is not a loopback address, but leads to the test server. For
  // localhost this DNS names another machine.
  vi.spyOn(dns.Resolver.prototype, "resolve4").mockImplementation(((
    name: string,
    done: (error: null, addresses: string[]) => void,
  ) =>
    done(null, [name === "localhost" ? "192.0.2.1" : "127.0.0.1"])) as never);
  vi.spyOn(dns.Resolver.prototype, "resolve6").mockImplementation(((
    _: string,
    done: (error: null, addresses: string[]) => void,
  ) => done(null, [])) as never);
});

const trusted = tls.getCACertificates("default");
const open: (() => void)[] = [];
afterEach(() => {
  for (const close of open.splice(0)) close();
  tls.setDefaultCACertificates(trusted);
  vi.unstubAllEnvs();
  vi.mocked(console.error).mockRestore?.();
});

/** A small SMTP server: what it was told before and after encryption, and its mails. */
async function server(options: {
  starttls?: boolean;
  tls?: boolean;
  auth?: boolean;
  silent?: boolean;
  /** Refuses every mail and repeats it in the answer. */
  refuse?: boolean;
}) {
  const seen = { plain: [] as string[], secure: [] as string[] };
  const mails: string[] = [];
  const secureContext = tls.createSecureContext({ key: pem, cert: pem });
  const talk = (socket: Socket, secure: boolean, greet: boolean) => {
    let buffer = "";
    let data = false;
    const say = (line: string) => socket.write(`${line}\r\n`);
    socket.on("error", () => {});
    if (greet) say("220 test");
    const read = (chunk: Buffer) => {
      buffer += chunk;
      for (;;) {
        const end = buffer.indexOf(data ? "\r\n.\r\n" : "\r\n");
        if (end < 0) return;
        const line = buffer.slice(0, end);
        buffer = buffer.slice(end + (data ? 5 : 2));
        if (data) {
          mails.push(line);
          data = false;
          say(
            options.refuse
              ? `554 5.7.1 rejected: ${line.replace(/\s+/g, " ")}`
              : "250 stored",
          );
          continue;
        }
        (secure ? seen.secure : seen.plain).push(line);
        const verb = line.split(" ")[0].toUpperCase();
        if (verb === "EHLO") {
          if (options.starttls && !secure) say("250-STARTTLS");
          if (options.auth) say("250-AUTH PLAIN");
          say("250 test");
        } else if (verb === "STARTTLS" && options.starttls) {
          say("220 go");
          socket.off("data", read);
          talk(
            new tls.TLSSocket(socket, { isServer: true, secureContext }),
            true,
            false,
          );
          return;
        } else if (verb === "AUTH" && options.auth) {
          const sent = line.split(" ")[2];
          const right = Buffer.from(`\0${user}\0${password}`).toString(
            "base64",
          );
          // A careless server that repeats what it was sent.
          say(sent === right ? "235 ok" : `535 5.7.8 refused: ${sent}`);
        } else if (verb === "DATA") {
          data = true;
          say("354 go");
        } else if (["MAIL", "RCPT", "QUIT"].includes(verb)) say("250 ok");
        else say("502 unknown command");
      }
    };
    socket.on("data", read);
  };
  const listener = options.tls
    ? tls.createServer({ key: pem, cert: pem }, (s) => talk(s, true, true))
    : createServer((s) => {
        if (!options.silent) talk(s, false, true);
        else open.push(() => s.destroy());
      });
  await new Promise<void>((ready) => listener.listen(0, "127.0.0.1", ready));
  open.push(() => listener.close());
  return { port: (listener.address() as AddressInfo).port, seen, mails };
}

/** Production settings, with exactly these for delivery. */
function configure(env: Record<string, string | number>) {
  for (const name of [
    "SMTP_HOST",
    "SMTP_PORT",
    "SMTP_USER",
    "SMTP_PASSWORD",
    "SMTP_PASSWORD_FILE",
    "SMTP_FROM",
    "RESEND_API_KEY",
    "RESEND_FROM",
    "ZACK_MAIL_LOG",
  ])
    vi.stubEnv(name, String(env[name] ?? ""));
  vi.stubEnv("BETTER_AUTH_URL", "https://zack.example.com");
}
const account = {
  SMTP_HOST: host,
  SMTP_USER: user,
  SMTP_PASSWORD: password,
  SMTP_FROM: "Zack <zack@example.test>",
};
const trustTestServer = () =>
  tls.setDefaultCACertificates([
    ...trusted,
    pem.slice(pem.indexOf("-----BEGIN CERTIFICATE-----")),
  ]);
const send = () =>
  webMailer().invitation({
    to: "jonas@example.test",
    language: "en",
    inviter: "Toni Hartwig",
    token: "t0ken",
    idempotencyKey: "invitation/1",
  });
/** Sends, expects a failure, and returns its code and what the log says. */
async function failure() {
  const log = vi.spyOn(console, "error").mockImplementation(() => {});
  const error = await send().then(
    () => null,
    (error: { code: string }) => error,
  );
  return { code: error?.code, log: log.mock.calls.join("\n") };
}

it("logs in and sends after STARTTLS, with the same Message-ID for a repeat, and wins over Resend", async () => {
  const smtp = await server({ starttls: true, auth: true });
  trustTestServer();
  configure({
    ...account,
    SMTP_PORT: smtp.port,
    RESEND_API_KEY: "re_test",
    RESEND_FROM: "zack@example.test",
  });
  const resend = vi.spyOn(globalThis, "fetch");
  await send();
  await send();
  expect(resend).not.toHaveBeenCalled();
  resend.mockRestore();
  expect(smtp.seen.plain.map((line) => line.split(" ")[0])).toEqual([
    "EHLO",
    "STARTTLS",
    "EHLO",
    "STARTTLS",
  ]);
  expect(smtp.seen.secure).toContain("RCPT TO:<jonas@example.test>");
  const [first, second] = smtp.mails;
  expect(first).toContain("From: Zack <zack@example.test>");
  expect(first).toContain("text/plain");
  expect(first).toContain("text/html");
  expect(first).toContain("https://zack.example.com/willkommen?token=t0ken");
  const id = (mail: string) => /^Message-ID: (.+)$/im.exec(mail)?.[1];
  expect(id(first)).toMatch(/^<[0-9a-f]{32}@example\.test>/);
  expect(id(second)).toBe(id(first));
});

it("refuses a server without STARTTLS before the login", async () => {
  const smtp = await server({ auth: true });
  configure({ ...account, SMTP_PORT: smtp.port });
  const { code, log } = await failure();
  expect(code).toBe("ZACK_MAIL_DELIVERY_FAILED");
  expect(log).toContain("no encrypted connection");
  expect(smtp.seen.plain.join()).not.toMatch(/AUTH|MAIL/);
  expect(smtp.mails).toEqual([]);
});

it("refuses a certificate it cannot verify", async () => {
  const smtp = await server({ starttls: true, auth: true });
  configure({ ...account, SMTP_PORT: smtp.port });
  vi.stubEnv("NODE_TLS_REJECT_UNAUTHORIZED", "0");
  const { code, log } = await failure();
  expect(code).toBe("ZACK_MAIL_DELIVERY_FAILED");
  expect(log).toContain("self-signed certificate");
  expect(smtp.mails).toEqual([]);
});

it("logs a refused login without the password, even when the server repeats it", async () => {
  const smtp = await server({ starttls: true, auth: true });
  trustTestServer();
  const wrong = "invented-wrong-2";
  configure({ ...account, SMTP_PORT: smtp.port, SMTP_PASSWORD: wrong });
  const { code, log } = await failure();
  expect(code).toBe("ZACK_MAIL_DELIVERY_FAILED");
  expect(log).toContain("the login failed, check SMTP_USER and the password");
  expect(log).toContain("535 5.7.8 refused: [password]");
  expect(log).not.toContain(wrong);
  expect(log).not.toContain(
    Buffer.from(`\0${user}\0${wrong}`).toString("base64"),
  );
});

it("does not send without the login when the server offers none", async () => {
  const smtp = await server({ starttls: true });
  trustTestServer();
  configure({ ...account, SMTP_PORT: smtp.port });
  expect((await failure()).code).toBe("ZACK_MAIL_DELIVERY_FAILED");
  expect(smtp.mails).toEqual([]);
});

it.each(["127.0.0.1", "localhost"])(
  "sends to %s without encryption or login behind a public address",
  async (local) => {
    const smtp = await server({});
    configure({
      SMTP_HOST: local,
      SMTP_PORT: smtp.port,
      SMTP_FROM: "zack@example.test",
    });
    expect(mailSetupProblem()).toBeNull();
    await send();
    expect(smtp.mails).toHaveLength(1);
  },
);

it("never asks DNS where localhost is, and checks its certificate by that name", async () => {
  const smtp = await server({ starttls: true });
  trustTestServer();
  configure({
    SMTP_HOST: "localhost",
    SMTP_PORT: smtp.port,
    SMTP_FROM: "zack@example.test",
  });
  const elsewhere = vi.mocked(dns.Resolver.prototype.resolve4);
  elsewhere.mockClear();
  await send();
  expect(elsewhere).not.toHaveBeenCalled();
  expect(smtp.mails).toHaveLength(1);
  expect(smtp.seen.secure).toContain("RCPT TO:<jonas@example.test>");
});

it("keeps the sign-in code and link out of the log when a server repeats the mail", async () => {
  const smtp = await server({ refuse: true });
  configure({
    SMTP_HOST: "127.0.0.1",
    SMTP_PORT: smtp.port,
    SMTP_FROM: "zack@example.test",
  });
  const log = vi.spyOn(console, "error").mockImplementation(() => {});
  await expect(
    sendOverSmtp("jonas@example.test", {
      subject: "Your code 428193",
      html: "<b>428193</b>",
      text: "Sign in: https://zack.example.com/login/link?token=t0k-en_1&next=x\nCode: 428193",
    }),
  ).rejects.toMatchObject({ code: "ZACK_MAIL_DELIVERY_FAILED" });
  const line = log.mock.calls.join("\n");
  expect(line).toContain("Subject: Your code [code]");
  expect(line).not.toContain("428193");
  expect(line).not.toContain("t0k-en_1");
});

it("reads the password from a file, without its last line break", async () => {
  const smtp = await server({ starttls: true, auth: true });
  trustTestServer();
  const file = join(mkdtempSync(join(tmpdir(), "zack-smtp-")), "password");
  writeFileSync(file, `${password}\n`);
  configure({
    ...account,
    SMTP_PORT: smtp.port,
    SMTP_PASSWORD: "",
    SMTP_PASSWORD_FILE: file,
  });
  await send();
  expect(smtp.mails).toHaveLength(1);
});

it("gives up on a server that says nothing", async () => {
  const smtp = await server({ silent: true });
  configure({ ...account, SMTP_PORT: smtp.port });
  const now = AbortSignal.timeout;
  const timeout = vi
    .spyOn(AbortSignal, "timeout")
    .mockImplementation(() => now.call(AbortSignal, 100));
  const { code, log } = await failure();
  expect(timeout).toHaveBeenCalledWith(10_000);
  timeout.mockRestore();
  expect(code).toBe("ZACK_MAIL_DELIVERY_FAILED");
  expect(log).toContain("no result within 10 seconds");
});

it("names what is missing and never falls back to Resend", async () => {
  const resend = { RESEND_API_KEY: "re_test", RESEND_FROM: "a@example.test" };
  configure({});
  expect(mailSetupProblem()).toContain("SMTP_HOST and SMTP_FROM");
  configure(resend);
  expect(mailSetupProblem()).toBeNull();
  configure(account);
  expect(mailSetupProblem()).toBeNull();
  for (const [change, name] of [
    [{ SMTP_FROM: "" }, "SMTP_FROM"],
    [{ SMTP_FROM: "Zack" }, "SMTP_FROM"],
    [{ SMTP_PORT: "smtp" }, "SMTP_PORT"],
    [{ SMTP_PASSWORD: "" }, "SMTP_PASSWORD"],
    [{ SMTP_USER: "" }, "SMTP_USER"],
    [{ SMTP_PASSWORD_FILE: "/nowhere/password" }, "SMTP_PASSWORD_FILE"],
  ] as const) {
    configure({ ...resend, ...account, ...change });
    expect(mailSetupProblem()).toContain(name);
    const { code, log } = await failure();
    expect(code).toBe("ZACK_MAIL_NOT_CONFIGURED");
    expect(log).toContain(name);
    vi.mocked(console.error).mockRestore();
  }
});

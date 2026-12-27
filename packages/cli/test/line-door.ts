import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { LineMessage } from "../src/line-state.ts";

type Message = Omit<LineMessage, "chat"> & { chat?: "private" | "group" };

export type Answer = {
  text: string;
  ref: string;
  replyTo?: string;
  id: string;
};

/**
 * A small stand-in for the listener's side of the door: it keeps the place
 * (`taken`), one listener per agent, and stores an answer once per `ref`.
 */
export async function startDoor() {
  const token = "invented-sign-in";
  let messages: Message[] = [];
  let place = -1;
  let open: { instance: string; response: ServerResponse } | undefined;
  let count = 0;
  const door = {
    url: "",
    token,
    answers: [] as Answer[],
    /** Every request, for order and counts. */
    calls: [] as { path: string; body: unknown }[],
    streams: 0,
    files: "old" as "on" | "off" | "old",
    requestedFiles: false,
    events: false,
    live: false,
    approvals: false,
    requestedApprovals: false,
    /** A server that says so without being asked. */
    pushesApprovals: false,
    /** The bot that is connected cannot show waiting calls. */
    oldBot: false,
    prompts: false,
    sets: false,
    chat: undefined as Message["chat"],
    telegram: undefined as string | undefined,
    question: false,
    sessions: false,
    projects: false,
    used: false,
    requestedEvents: false,
    requestedThreads: false,
    requestedWork: false,
    requestedWorkEvents: false,
    workEvents: false,
    workFiles: false,
    workQuestions: false,
    workStopCard: false,
    workAdd: false,
    workTalk: false,
    requestedWorkAdd: false,
    joins: [] as Record<string, unknown>[],
    /** Whether a further message may still join. Undefined: it is gone. */
    mayJoin: true as boolean | undefined,
    workDrafts: false,
    requestedWorkDrafts: false,
    workJobs: false,
    requestedWorkJobs: false,
    requestedWorkQuestions: false,
    requestedWorkFiles: false,
    workUploads: new Map<string, { id: string; bytes: Buffer }>(),
    control(name: string, body: object) {
      if (open) send(open.response, name, body);
    },
    work: false,
    jobs: new Map<string, object>(),
    replies: new Map<string, unknown>(),
    offer(row: object) {
      if (open) send(open.response, "work", row);
    },
    linkId: "00000000-0000-4000-8000-000000000100" as string | null,
    personId: "00000000-0000-4000-8000-000000000101",
    agentId: "00000000-0000-4000-8000-000000000102",
    inputs: new Map<string, Buffer>(),
    uploads: [] as Buffer[],
    receipts: [] as (() => void)[],
    chunked: false,
    aborted: 0,
    /** Next requests to `path` fail: before they count, or after. */
    broken: [] as {
      path: string;
      how:
        | "before"
        | "after"
        | "slow_down"
        | "server_error"
        | "invalid_receipt"
        | "input"
        | "hang"
        | "holdReceipt"
        | "files_unavailable"
        | "unknown";
    }[],
    refuse: undefined as { status: number; reason?: string } | undefined,
    /** Only this message can be confirmed, which confirms the earlier too. */
    confirmOnly: undefined as string | undefined,
    silent: false,
    chores: [] as { status: number; body?: unknown }[],
    language: "en",
    rename(handle: string) {
      const ids = door.requestedFiles && door.files !== "old";
      if (open)
        send(open.response, "ready", {
          heartbeatMs: 20_000,
          agent: { handle, name: "Desk", ...(ids && { id: door.agentId }) },
          person: {
            handle: "mia",
            name: "Mia",
            language: door.language,
            telegram: door.telegram,
            ...(ids && { id: door.personId }),
          },
          linked: !!door.linkId,
          ...(ids && { linkId: door.linkId }),
          ...(ids && door.files === "on" && { files: 1 }),
          ...(door.events &&
            door.requestedEvents && {
              events: 1,
              ...(door.live && { live: 1 }),
              ...((door.pushesApprovals ||
                (door.approvals && door.requestedApprovals)) && {
                approvals: 1,
              }),
              ...(door.prompts && { prompts: 1 }),
              ...(door.work && door.requestedWork && { work: 1 }),
              ...(door.work &&
                door.workEvents &&
                door.requestedWorkEvents && { workEvents: 1 }),
              ...(door.work &&
                door.workFiles &&
                door.requestedWorkFiles && { workFiles: 1 }),
              ...(door.work &&
                door.workQuestions &&
                door.requestedWorkQuestions && { workQuestions: 1 }),
              ...(door.work &&
                door.workDrafts &&
                door.requestedWorkDrafts && { workDrafts: 1 }),
              ...(door.work &&
                door.workJobs &&
                door.requestedWorkJobs && { workJobs: 1 }),
              ...(door.workStopCard && { workStopCard: 1 }),
              ...(door.workAdd && door.requestedWorkAdd && { workAdd: 1 }),
              ...(door.workTalk && { workTalk: 1 }),
              ...(door.sets && { sets: 1 }),
              ...(door.used && { used: 1 }),
              ...(door.sessions && { sessions: 1 }),
              ...(door.projects && { projects: 1 }),
              ...(door.question && { question: 1 }),
            }),
        });
    },
    ask(fields: object) {
      if (open) send(open.response, "event", { kind: "ask", ...fields });
    },
    approve(id: string, answer: string) {
      if (open) send(open.response, "event", { kind: "approve", id, answer });
    },
    event(run: string, kind = "stop") {
      if (open) send(open.response, "event", { kind, run });
    },
    /** Answers like a proxy whose server is away. */
    away: undefined as number | undefined,
    say(text: string, more: Partial<Message> = {}) {
      count += 1;
      const message: Message = {
        id: `00000000-0000-4000-8000-${String(count).padStart(12, "0")}`,
        text,
        at: new Date().toISOString(),
        replyTo: null,
        chat: door.chat,
        ...more,
      };
      messages.push(message);
      if (open) send(open.response, "message", message);
      return message.id;
    },
    /** The same message once more, as after a lost confirmation. */
    again(id: string) {
      const message = messages.find((m) => m.id === id);
      if (open) send(open.response, "message", message);
    },
    taken: () => messages.slice(0, place + 1).map((m) => m.id),
    drop() {
      open?.response.destroy();
      open = undefined;
    },
    forget() {
      messages = [];
      place = -1;
    },
    replace() {
      if (open) send(open.response, "replaced", {});
    },
    connected: () => open?.instance,
    async stop() {
      door.drop();
      server.closeAllConnections();
      await new Promise((resolve) => server.close(resolve));
    },
  };
  const send = (response: ServerResponse, event: string, data: unknown) =>
    response.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
  const server = createServer(async (request, response) => {
    const url = new URL(request.url ?? "/", "http://door");
    const path = url.pathname.replace("/api/v1/line/agent/", "");
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk);
    const raw = Buffer.concat(chunks);
    if (path === "/api/auth/oauth2/token") {
      response.writeHead(400).end(JSON.stringify({ error: "invalid_grant" }));
      return;
    }
    const upload = path === "files/answer" || path === "files/put";
    const body = upload
      ? JSON.parse(
          Buffer.from(
            String(request.headers["x-line-meta"]),
            "base64url",
          ).toString(),
        )
      : raw.length
        ? JSON.parse(raw.toString())
        : undefined;
    door.calls.push({ path, body });
    const reply = (status: number, value: unknown) =>
      response
        .writeHead(status, { "content-type": "application/json" })
        .end(JSON.stringify(value));
    const no = (status: number, reason?: string) =>
      reply(status, {
        ok: false,
        error: { code: "x", reason, message: "No.", hint: "" },
      });
    if (door.away) return response.writeHead(door.away).end("Not here");
    if (request.headers.authorization !== `Bearer ${token}`)
      return no(401, "sign_in");
    if (door.refuse) return no(door.refuse.status, door.refuse.reason);
    if (path.startsWith("/api/v1/chores/") && request.method === "POST") {
      const next = door.chores.shift();
      return next ? reply(next.status, next.body) : no(404, "unknown");
    }
    const at = door.broken.findIndex((b) => b.path === path);
    const broken = at < 0 ? undefined : door.broken.splice(at, 1)[0].how;
    if (broken === "before") return response.destroy();
    if (broken === "server_error") return no(503, "unknown");
    if (broken === "invalid_receipt")
      return reply(200, { ok: true, data: { accepted: false } });
    if (broken === "input") return no(400, "input");
    if (broken === "slow_down") return no(409, "slow_down");
    if (broken === "unknown") return no(404, "unknown");
    if (broken === "files_unavailable") return no(409, "files_unavailable");
    if (broken === "hang") {
      response
        .writeHead(200, { "content-type": "application/octet-stream" })
        .write("a");
      response.on("close", () => {
        door.aborted += 1;
      });
      return;
    }
    const done = (value: unknown) =>
      broken === "holdReceipt"
        ? door.receipts.push(() => reply(200, value))
        : broken === "after"
          ? response.destroy()
          : reply(200, value);
    if (path === "stream") {
      const instance = url.searchParams.get("instance") ?? "";
      if (open && open.instance !== instance) {
        if (url.searchParams.get("take") !== "1") return no(409, "listening");
        send(open.response, "replaced", {});
      }
      open?.response.end();
      open = { instance, response };
      door.streams += 1;
      response.on("close", () => {
        if (open?.response === response) open = undefined;
      });
      response.writeHead(200, { "content-type": "text/event-stream" });
      if (door.silent) return response.write(": nothing\n\n");
      door.requestedFiles = url.searchParams.get("files") === "1";
      door.requestedEvents = url.searchParams.get("events") === "1";
      door.requestedThreads = url.searchParams.get("threads") === "1";
      door.requestedApprovals = url.searchParams.get("approvals") === "1";
      door.requestedWork = url.searchParams.get("work") === "1";
      door.requestedWorkAdd = url.searchParams.get("workAdd") === "1";
      door.requestedWorkDrafts = url.searchParams.get("workDrafts") === "1";
      door.requestedWorkJobs = url.searchParams.get("workJobs") === "1";
      door.requestedWorkQuestions =
        url.searchParams.get("workQuestions") === "1";
      door.requestedWorkFiles = url.searchParams.get("workFiles") === "1";
      door.requestedWorkEvents = url.searchParams.get("workEvents") === "1";
      door.rename("desk");
      if (door.requestedWork && door.events && door.work)
        for (const job of door.jobs.values()) door.offer(job);
      for (const message of messages.slice(place + 1))
        send(response, "message", message);
      return;
    }
    if (path === "event" && door.events && door.requestedEvents)
      return done({
        ok: true,
        data: {
          sent: true,
          ...(body.approvals && door.oldBot && { approvals: false }),
        },
      });
    if (path === "work/event" && door.workEvents && door.requestedWorkEvents)
      return done({ ok: true, data: { sent: true } });
    if (path === "work/join") {
      door.joins.push(body);
      if (door.mayJoin === undefined) return no(404, "unknown");
      return done({ ok: true, data: { join: door.mayJoin } });
    }
    if (path === "work/schedule") {
      const row = door.jobs.get(body.run) as
        | Record<string, unknown>
        | undefined;
      if (
        row?.target !== "private" ||
        row.link !== body.link ||
        door.linkId !== body.link ||
        "text" in row
      )
        return no(404, "unknown");
      return done({ ok: true, data: { prompt: row.prompt } });
    }
    if (path === "work/answer" && body.kind === "draft") {
      door.replies.set(body.run, body);
      return done({ ok: true, data: { accepted: true } });
    }
    if (path === "work/answer") {
      if (!door.jobs.delete(body.run) && !door.replies.has(body.run))
        return no(404, "unknown");
      if (!door.replies.has(body.run)) door.replies.set(body.run, body.parts);
      for (const id of body.joined ?? []) door.jobs.delete(id);
      return done({ ok: true, data: { accepted: true } });
    }
    if (path === "taken") {
      if (door.confirmOnly && body.id !== door.confirmOnly)
        return response.destroy();
      const index = messages.findIndex((m) => m.id === body.id);
      if (index < 0) return no(404, "unknown");
      place = Math.max(place, index);
      return done({ ok: true, data: { taken: true } });
    }
    if (path.startsWith("files/") && body.run) {
      if (
        !door.workFiles ||
        !door.requestedWorkFiles ||
        !door.jobs.has(body.run)
      )
        return no(404, "unknown");
      if (path === "files/get") {
        const bytes = door.inputs.get(body.id);
        if (!bytes) return no(404, "unknown");
        response.writeHead(200, { "content-type": "application/octet-stream" });
        response.end(bytes);
        return;
      }
      if (path === "files/put") {
        const key = `${body.run}:${body.part}`;
        const file = door.workUploads.get(key) ?? {
          id: crypto.randomUUID(),
          bytes: raw,
        };
        door.workUploads.set(key, file);
        return done({ ok: true, data: { id: file.id, size: raw.length } });
      }
      return no(404, "unknown");
    }
    if (path.startsWith("files/")) {
      const parent = messages.find(
        (m) => m.id === (body.messageId ?? body.replyTo),
      );
      if (
        !door.requestedFiles ||
        door.files === "old" ||
        !parent ||
        !door.linkId ||
        body.linkId !== door.linkId ||
        parent.linkId !== body.linkId ||
        parent.from !== "telegram"
      )
        return no(404, "unknown");
      if (path !== "files/text" && door.files === "off")
        return no(409, "files_off");
      if (path === "files/get") {
        const input = door.inputs.get(body.id);
        if (!input || !parent.files?.some((file) => file.id === body.id))
          return no(404, "unknown");
        response.writeHead(200, {
          "content-type": "application/octet-stream",
          ...(!door.chunked && { "content-length": input.length }),
        });
        if (broken === "holdReceipt") {
          door.receipts.push(() => response.end(input));
          return;
        }
        response.write(input);
        return response.end();
      }
      if (upload) {
        if (
          request.headers["content-type"] !== "application/octet-stream" ||
          request.headers["accept-encoding"] !== "identity" ||
          request.headers["cache-control"] !== "no-store" ||
          (!door.sets && body.set) ||
          body.ref !==
            `${body.replyTo}.file${body.set?.n > 1 ? `.${body.set.n}` : ""}`
        )
          return no(422, "input");
        door.uploads.push(raw);
      }
    }
    if (path === "answer" || upload || path === "files/text") {
      let stored = door.answers.find((a) => a.ref === body.ref);
      if (!stored) {
        stored = { ...body, id: `answer-${door.answers.length}` } as Answer;
        door.answers.push(stored);
      }
      return done({ ok: true, data: { id: stored.id, linked: true } });
    }
    return no(404, "unknown");
  });
  await new Promise<void>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve()),
  );
  door.url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  return door;
}
export type Door = Awaited<ReturnType<typeof startDoor>>;

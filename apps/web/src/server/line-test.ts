// biome-ignore-all lint/suspicious/noExplicitAny: what came over the wire, as each test expects it
import type { Db, EventBus, OpContext } from "@zack/core";
import { expect } from "vitest";
import { createLineHandler } from "./line.server";

/** The door as the bot and a listener use it, for the tests of the line. */
export type Frame = { event: string; id?: string; data: any };
export type Answer = { status: number; data: any; error: any };
const origin = "https://zack.example.test";
export const chat = (id: string) => ({ kind: "private", id });

export function doorOf(
  runtime: () => { db: Db; bus: EventBus; push?: OpContext["push"] },
) {
  const line = createLineHandler(async () => runtime());
  const request = (
    token: string | null,
    path: string,
    body?: unknown,
    init: RequestInit = {},
  ) =>
    line(
      new Request(`${origin}/api/v1/line/${path}`, {
        method: body === undefined ? "GET" : "POST",
        headers: {
          ...(token && { authorization: `Bearer ${token}` }),
          ...(body !== undefined && { "content-type": "application/json" }),
        },
        body:
          body === undefined || typeof body === "string"
            ? body
            : JSON.stringify(body),
        ...init,
      }),
      path.split("?")[0],
    );
  async function post(token: string | null, path: string, body: unknown = {}) {
    const response = await request(token, path, body);
    const { data, error } = await response.json();
    return { status: response.status, data, error } as Answer;
  }
  /** An open stream, read until `close`. */
  async function listen(token: string, path: string) {
    const controller = new AbortController();
    const response = await request(token, path, undefined, {
      signal: controller.signal,
    });
    expect(response.headers.get("content-type")).toMatch(/event-stream/);
    const frames: Frame[] = [];
    const state = { ended: false, raw: "" };
    const pump = (async () => {
      const reader = response.body?.getReader();
      const decoder = new TextDecoder();
      let rest = "";
      while (reader) {
        const { done, value } = await reader
          .read()
          .catch(() => ({ done: true, value: undefined }));
        if (done) break;
        const text = decoder.decode(value, { stream: true });
        state.raw += text;
        const parts = (rest + text).split("\n\n");
        rest = parts.pop() ?? "";
        for (const part of parts) {
          const field = (name: string) =>
            new RegExp(`^${name}: (.*)$`, "m").exec(part)?.[1];
          const data = field("data");
          if (data)
            frames.push({
              event: field("event") ?? "message",
              id: field("id"),
              data: JSON.parse(data),
            });
        }
      }
      state.ended = true;
    })();
    const until = async (check: () => boolean, ms = 4000) => {
      const end = Date.now() + ms;
      while (!check() && Date.now() < end)
        await new Promise((resolve) => setTimeout(resolve, 10));
      expect(check(), JSON.stringify(frames)).toBe(true);
    };
    const of = (event: string) =>
      frames.filter((frame) => frame.event === event).map(({ data }) => data);
    const stream = {
      frames,
      state,
      of,
      until,
      texts: () => of("message").map(({ text }) => text as string),
      ended: () => until(() => state.ended),
      async close() {
        controller.abort();
        await pump;
      },
    };
    await until(() => state.ended || of("ready").length > 0);
    return stream;
  }
  return { line, request, post, listen };
}
/** Long enough for an event that must not come. */
export const quiet = () => new Promise((resolve) => setTimeout(resolve, 150));

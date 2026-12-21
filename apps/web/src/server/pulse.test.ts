import { afterEach, expect, it, vi } from "vitest";
import { Route } from "../routes/api/v1/pulse";
import { sessionIdentity } from "./auth.server";

vi.mock("./runtime.server", () => ({ getRuntime: async () => ({ db: {} }) }));
vi.mock("./auth.server", () => ({
  sessionIdentity: vi.fn(async () => ({ actor: { id: "viewer" } })),
}));
vi.mock("./oauth.server", () => ({
  isApiToken: () => false,
  oauthActor: async () => null,
}));
vi.mock("@zack/core", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@zack/core")>()),
  readPulse: async () => ({ waitingOnYou: 1 }),
}));

const origin = "https://zack.example.test";
function pulse(headers: Record<string, string>) {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  const request = new Request(`${origin}/api/v1/pulse`, {
    headers: { cookie: "better-auth.session_token=test", ...headers },
  });
  const handlers = Route.options.server?.handlers as {
    GET: (input: { request: Request }) => Promise<Response>;
  };
  return handlers.GET({ request });
}
afterEach(() => {
  vi.clearAllMocks();
  vi.unstubAllEnvs();
});
it.each(["", "Basic invalid", "Bearer", "Bearer invalid"])(
  "rejects Authorization %j without falling back to cookies",
  async (authorization) => {
    expect((await pulse({ authorization })).status).toBe(401);
    expect(sessionIdentity).not.toHaveBeenCalled();
  },
);
it("denies a foreign cookie origin before session lookup", async () => {
  expect((await pulse({ origin: `${origin}.elsewhere.test` })).status).toBe(
    403,
  );
  expect(sessionIdentity).not.toHaveBeenCalled();
});
it("reads the same-origin session without provisioning or refreshing", async () => {
  const response = await pulse({ origin });
  expect(response.status).toBe(200);
  expect(sessionIdentity).toHaveBeenCalledWith(
    expect.any(Headers),
    expect.any(Boolean),
    true,
  );
});

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { Connections } from "./Connections";

vi.mock("../shell/data", () => ({
  useMe: () => ({ id: "toni", handle: "toni", role: "owner" }),
  useActors: () => ({ agents: [{ handle: "demo-agent", ownerId: "toni" }] }),
}));

it("points an agent without sign-ins to the connect prompt", () => {
  const html = renderToStaticMarkup(
    <LanguageProvider language="de">
      <QueryClientProvider client={new QueryClient()}>
        <Connections rows={[]} own />
      </QueryClientProvider>
    </LanguageProvider>,
  );
  expect(html).toContain("Noch keine Anmeldung");
  expect(html).not.toContain("Einstellungen des Agenten");
  expect(html).toContain('href="#connect"');
});

it.each([
  ["en", "Use the browser with your sign-ins", "Use the computer"],
  ["de", "Browser mit deinen Logins", "Computer bedienen"],
] as const)(
  "draws a stored suggestion for a %s viewer and leaves typed ones as they are",
  (language, browser, computer) => {
    const client = new QueryClient();
    const rows = [
      {
        id: "c1",
        agent: "demo-agent",
        agentName: "Demo Agent",
        owner: "toni",
        client: "Claude Code",
        verifiedHost: null,
        access: "work" as const,
        workFrom: "owner" as const,
        hooks: {},
        createdAt: "2026-12-09T09:00:00Z",
        lastUsedAt: null,
        expiresAt: null,
        // Legacy suggestion, English help text and free text.
        capabilities: [
          "Browser mit deinen Logins",
          "Use the computer",
          "Eigene Notiz",
        ],
      },
    ];
    const html = renderToStaticMarkup(
      <LanguageProvider language={language}>
        <QueryClientProvider client={client}>
          <Connections rows={rows} own />
        </QueryClientProvider>
      </LanguageProvider>,
    );
    expect(html).toContain(browser);
    expect(html).toContain(computer);
    expect(html).toContain("Eigene Notiz");
    if (language === "en") expect(html).not.toContain("Browser mit");
  },
);

it.each([
  ["en", "Not connected since 20 Dec", "Codex there."],
  ["de", "Seit 20. Dez. nicht mehr verbunden", "dort in Codex ein."],
] as const)(
  "says in %s that an agent lost its connection, and what to do",
  (language, since, step) => {
    const client = new QueryClient();
    const row = {
      agent: "codex-toni",
      agentName: "Codex",
      owner: "toni",
      client: "Codex auf Mac",
      verifiedHost: null,
      access: "work" as const,
      workFrom: "owner" as const,
      hooks: {},
      createdAt: "2026-12-09T12:00:00Z",
      lastUsedAt: "2026-12-20T12:00:00Z",
      expiresAt: null,
      capabilities: [],
      wakeStatus: "runner_stopped",
    };
    const draw = (lostAt: string | null) => {
      return renderToStaticMarkup(
        <LanguageProvider language={language}>
          <QueryClientProvider client={client}>
            <Connections rows={[{ id: "c1", ...row, lostAt }]} own />
          </QueryClientProvider>
        </LanguageProvider>,
      );
    };
    const lost = draw("2026-12-21T09:00:00Z");
    expect(lost).toContain(
      language === "en" ? "Codex on Mac" : "Codex auf Mac",
    );
    expect(lost.split("</summary>")[0]).toContain(
      language === "en" ? "Lost" : "Getrennt",
    );
    expect(lost).toContain(
      language === "en" ? "Agent settings" : "Einstellungen des Agenten",
    );
    expect(lost).toContain(since);
    expect(lost).toContain(step);
    expect(draw(null)).not.toContain(since);
  },
);

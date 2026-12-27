import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { translator } from "@zack/i18n";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { ChoreResult } from "../history/ChoreResult";
import type { HistoryEvent } from "../history/describe";
import { LanguageProvider } from "../i18n";
import { choreCard } from "../inbox/cards/chore-access";
import type { InboxItem } from "../inbox/model";
import { toast } from "../ui/Toast";
import { PersonalChores } from "./ChoreActivity";
import { ChoreCandidate } from "./ChoreCandidate";
import { ChoreSettings } from "./ChoreSettings";
import { ChoreSwitch } from "./ChoreSwitch";
import {
  activity,
  choresQuery,
  type Dashboard,
  groupPicks,
  liveChores,
  movePick,
  requestState,
} from "./chores";

type Ended = NonNullable<HistoryEvent["chore"]>;
const viewer = vi.hoisted(() => ({ id: "june", role: "owner", key: false }));
vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  Link: (props: { params?: { id?: string }; children: ReactNode }) => (
    <a href={props.params?.id ? `/wiki/saved/${props.params.id}` : "/"}>
      {props.children}
    </a>
  ),
}));
vi.mock("../ui/Toast", () => ({ toast: vi.fn() }));
vi.mock("../shell/data", () => ({
  useMe: () => viewer,
  useAi: () => viewer.key,
  useProjects: () => ({
    bySlug: new Map([["art", { name: "Art" }]]),
    list: [],
  }),
}));

const agent = {
  id: "a",
  agent: "sun",
  name: "Sun",
  person: "may",
  personId: "may",
  enabled: true,
  seenAt: null,
  online: false,
  pauseUntil: null,
  atOnce: 1,
  writable: true,
  readOnlyConnections: [],
};
const pick = {
  agent: "sun",
  project: "art",
  position: 0,
  enabled: true,
  seenAt: null,
  online: false,
  pauseUntil: null,
  atOnce: 1,
  hidden: 2,
  total: 5,
  warnings: [{ reason: "agent_projects", fix: "may" }],
  requestable: ["art"],
  requests: [],
};
const request = {
  agent: "sun",
  kind: "view",
  project: "art",
  connection: null,
  state: "requested",
  cardId: "card",
  id: "ask",
};
const work = {
  job: "memory.check",
  reason: null,
  urgent: false,
  source: null,
  state: "leased",
  agent: "sun",
  createdAt: "2026-11-01",
  held: false,
};

function render(
  children: ReactNode,
  data: Partial<Dashboard> = {},
  language: "en" | "de" = "en",
) {
  const client = new QueryClient();
  const dashboard: Dashboard = {
    agents: [agent],
    picks: [pick],
    requests: [],
    work: [work],
    ...data,
  };
  client.setQueryData(choresQuery.queryKey, dashboard);
  return renderToStaticMarkup(
    <LanguageProvider language={language}>
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    </LanguageProvider>,
  );
}

it("exposes the switch only to the agent's own person and keeps workspace settings owner-only", () => {
  const both = (
    <>
      <ChoreSwitch id="a" />
      <ChoreSettings />
    </>
  );
  expect(render(both)).not.toContain('role="switch"');
  viewer.id = "may";
  viewer.role = "member";
  try {
    const member = render(both);
    expect(member).toContain('role="switch"');
    expect(member).toContain("The listener is not running");
    expect(member).not.toContain("Add agent");
    expect(render(<PersonalChores />)).toContain("Finished and failed chores");
    expect(
      render(<PersonalChores />, { agents: [{ ...agent, enabled: false }] }),
    ).toBe("");
    const personal = render(<PersonalChores />, {
      work: [work, { ...work, job: "source.voice" }],
    });
    expect(personal).toContain("Voice memos");
    expect(personal).not.toContain("Wiki");
  } finally {
    viewer.id = "june";
    viewer.role = "owner";
  }
});

it("offers requests only for the agent's missing access and points human access to Groups", () => {
  const shown = render(<ChoreSettings />);
  expect(shown).toContain("2 of 5 pages hidden");
  expect(shown).toContain("Request access");
  expect(shown).toContain(
    "at least one selected agent has workspace chores enabled",
  );
  expect(shown).toContain("entire backlog");
  const groups = render(<ChoreSettings />, {
    picks: [
      {
        ...pick,
        warnings: [{ reason: "person_access", fix: "groups" }],
        requestable: [],
      },
    ],
  });
  expect(groups).toContain("Groups");
  expect(groups).not.toContain("Request access");
  expect(render(<ChoreSettings />, { requests: [request] })).toContain(
    "Requested",
  );
  expect(
    render(<ChoreSettings />, {
      requests: [{ ...request, state: "declined" }],
    }),
  ).toContain("Declined");
  viewer.key = true;
  try {
    expect(render(<ChoreSettings />)).toContain("busy, the work waits");
    expect(render(<ChoreSettings />, {}, "de")).toContain(
      "nutzt Zack den API-Schlüssel",
    );
  } finally {
    viewer.key = false;
  }
});

it("moves all project scopes together and preserves the remaining order", () => {
  const choices = [
    pick,
    { ...pick, agent: "sky", project: null },
    { ...pick, project: "shop" },
  ];
  const groups = groupPicks(choices);
  expect(movePick(groups, 0, 1).flatMap((g) => g.rows)).toEqual([
    choices[1],
    choices[0],
    choices[2],
  ]);
  expect(groups[0].agent).toBe("sun");
});

it("keeps decisions tied to one project or installation and permits one open request", () => {
  expect(requestState([request], { agent: "sun" })).toBe("busy");
  expect(requestState([request], { agent: "sun", project: "art" })).toBe(
    "requested",
  );
  const declined = {
    ...request,
    kind: "work",
    project: null,
    connection: "one",
    state: "declined",
  };
  expect(requestState([declined], { agent: "sun", connection: "two" })).toBe(
    "available",
  );
  expect(requestState([declined], { agent: "sun", connection: "one" })).toBe(
    "declined",
  );
});

it("separates waiting from running work and explains who can take it", () => {
  const waiting = { ...work, agent: null, state: "waiting" };
  const jobs = [work, waiting, work];
  expect(activity(jobs).map((row) => row.count)).toEqual([2, 1]);
  const shown = render(<ChoreSettings />, { work: jobs, picks: [] });
  expect(shown).toContain("Waiting for an owner");
  expect(shown).toContain("@sun · In progress");
  const chat = (id: string, urgent: boolean) => ({
    ...waiting,
    job: "source.file",
    urgent,
    source: { id, title: `Chat ${id}` },
  });
  const chats = [chat("one", true), chat("two", false)];
  expect(activity(chats)).toHaveLength(2);
  const own = render(<PersonalChores />, { work: chats });
  expect(own).toContain('<a href="/wiki/saved/two">Chat two</a>');
  expect(own.match(/Urgent/g)).toHaveLength(1);
  expect(own).not.toContain("earlier part");
  const held = [{ ...chats[1], held: true }];
  expect(render(<PersonalChores />, { work: held })).toContain(
    "Waiting for an earlier part of this chat",
  );
});

it("shows the current handle, project and exact permission, and arms both swipes", async () => {
  const decide = vi.fn(async () => {});
  const item = {
    kind: "notice",
    action: "chore-access",
    projectId: "p",
    meta: {
      kind: "chore_access",
      agentId: "a",
      agent: "old",
      access: "view",
      id: "ask",
    },
  } as unknown as InboxItem;
  const card = choreCard(
    item,
    translator("en"),
    new Map([["a", { handle: "sun" }]]),
    new Map([["p", { name: "Art" }]]),
    decide,
  );
  expect(card?.title).toBe(
    "Allow @sun to view Art and its subprojects for workspace chores?",
  );
  expect(card?.options.map((o) => [o.label, o.arm, o.undo])).toEqual([
    ["Allow", true, "none"],
    ["Decline", true, "none"],
  ]);
  for (const option of card?.options ?? []) await option.run();
  expect(decide.mock.calls).toEqual([
    ["ask", true],
    ["ask", false],
  ]);
  expect(
    choreCard(
      { ...item, action: "declined" },
      translator("en"),
      new Map(),
      new Map(),
      decide,
    ),
  ).toBeNull();
});

it("offers Save for my offline agent, Request after choosing another person's projects, and cancellation while waiting", () => {
  const pending = [{ ...request, project: null, kind: "enable" }];
  const choice = (
    personId: string,
    requests: Dashboard["requests"] = [],
    language: "en" | "de" = "en",
  ) =>
    render(
      <ChoreCandidate
        who={{ ...agent, enabled: false, personId }}
        requests={requests}
        editing
        busy={false}
        onEdit={vi.fn()}
        onSave={vi.fn()}
      />,
      {},
      language,
    );
  const mine = choice(viewer.id);
  expect(mine).toContain("Saving turns on workspace chores for @sun.");
  expect(mine).toContain("Save");
  expect(mine).not.toContain("Request");
  const theirs = choice("may");
  expect(theirs).toContain("until zack line runs on its computer");
  expect(theirs).toContain("Selected projects and their subprojects");
  expect(theirs).toContain("Request");
  expect(choice("may", [], "de")).toContain("Anfragen");
  const waiting = choice("may", pending);
  expect(waiting).toContain("Requested");
  expect(waiting).toContain("Cancel request");
  expect(waiting).not.toContain("fieldset");
  const state = { agents: [agent], requests: pending, picks: [], work: [] };
  expect(liveChores.refetchInterval({ state: { data: state } })).toBe(2000);
  expect(
    liveChores.refetchInterval({ state: { data: { ...state, requests: [] } } }),
  ).toBe(30000);
});

it("names visible projects and confirms only an applied inbox decision", async () => {
  const item = {
    action: "chore-access",
    meta: {
      kind: "chore_access",
      agent: "sun",
      access: "enable",
      id: "ask",
      selected: true,
      projects: ["p"],
    },
  } as unknown as InboxItem;
  const decide = vi
    .fn()
    .mockResolvedValueOnce({ state: "declined" })
    .mockResolvedValueOnce({ state: "allowed" });
  const card = choreCard(
    item,
    translator("en"),
    new Map(),
    new Map([["p", { name: "Workshop" }]]),
    decide,
  );
  expect(card?.title).toBe("Allow @sun to do workspace chores in Workshop?");
  expect(
    choreCard(item, translator("en"), new Map(), new Map(), decide)?.title,
  ).toContain("selected projects");
  await card?.options[0].run();
  expect(toast).not.toHaveBeenCalled();
  await card?.options[0].run();
  expect(toast).toHaveBeenCalledWith("Workspace chores are on for @sun.");
});

const ended = {
  job: "source.file" as const,
  failed: false,
  reason: null,
  tries: 1,
  title: "Kiln talk",
  pages: [{ slug: "kiln", title: "Kiln" }],
  retryId: null,
};

it("tells how a chore ended: reason, tries and pages, in both languages", () => {
  const show = (chore: Partial<Ended>, language?: "en" | "de") =>
    render(<ChoreResult chore={{ ...ended, ...chore }} />, {}, language);
  expect(show({})).toContain("1 try");
  expect(show({})).toContain("Kiln");
  expect(show({})).not.toContain("Try again");
  const failed = { failed: true, tries: 3, pages: [] };
  for (const [reason, english, german] of [
    ["format", "did not fit the format", "Format"],
    ["timeout", "finish in time", "rechtzeitig"],
    ["program", "the program failed", "Programm"],
    ["access", "lacked access", "Zugriff"],
    [null, "Could not finish", "Nicht abgeschlossen"],
  ] as const) {
    expect(show({ ...failed, reason })).toContain(english);
    expect(show({ ...failed, reason })).toContain("3 tries");
    expect(show({ ...failed, reason }, "de")).toContain(german);
    expect(show({ ...failed, reason }, "de")).toContain("3 Versuche");
  }
  expect(show({ ...failed, retryId: "a" })).toContain("Try again");
});

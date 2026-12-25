import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { type CrmContact, contactQuery } from "./api";
import { ContactSheet } from "./ContactSheet";

const level = vi.hoisted(() => ({ now: "view" }));
vi.mock("../shell/data", async (original) => ({
  ...(await original<object>()),
  useProjects: () => {
    const project = { id: "p", slug: "garden", level: level.now };
    return {
      list: [project],
      byId: new Map([["p", project]]),
      bySlug: new Map([["garden", project]]),
    };
  },
  useMe: () => ({ role: "member", kind: "human", handle: "lea" }),
  useActors: () => ({ humans: [], agents: [], byHandle: new Map() }),
}));
// A portal renders nothing on the server.
vi.mock("../ui/Dialog", async (original) => ({
  ...(await original<object>()),
  Sheet: ({ children }: { children: ReactNode }) => children,
  SheetClose: () => null,
}));

const contact = {
  id: "c",
  projectId: "p",
  name: "Ida Berg",
  stage: "lead",
  company: null,
  role: null,
  email: null,
  phone: null,
  valueCents: null,
  nextStep: null,
  nextStepOn: null,
  nextStepTask: null,
  notes: null,
  archivedAt: null,
} as CrmContact;
function show(shown: CrmContact) {
  const client = new QueryClient();
  client.setQueryData(contactQuery("c").queryKey, {
    contact: shown,
    interactions: [],
    meetings: [],
  } as never);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LanguageProvider language="en">
        <ContactSheet contactId="c" onClose={() => {}} />
      </LanguageProvider>
    </QueryClientProvider>,
  );
}

it("gives examples and hints only where a contact can be changed", () => {
  level.now = "edit";
  const open = show(contact);
  expect(open).toContain('placeholder="e.g. Send the proposal"');
  expect(open).toContain("The first meeting moves the stage");
  level.now = "view";
  const closed = show(contact);
  expect(closed).toContain("Ida Berg");
  expect(closed).toContain("Nothing logged yet");
  expect(closed).not.toContain("The first meeting");
  expect(closed).not.toContain("placeholder=");
});

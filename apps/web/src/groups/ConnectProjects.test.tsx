import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import type { AgentProjects } from "./agent-model";
import { ConnectProjects, projectsKnown } from "./ConnectProjects";

const data: AgentProjects = {
  enforced: true,
  agent: null,
  person: null,
  chosen: null,
  projects: [
    {
      slug: "garden",
      name: "Garden",
      archived: false,
      parent: null,
      most: "edit",
    },
  ],
};
const show = (query: { data?: AgentProjects; isError?: boolean }) =>
  renderToStaticMarkup(
    <LanguageProvider language="en">
      <ConnectProjects
        query={
          {
            isError: false,
            isFetching: false,
            refetch: vi.fn(),
            ...query,
          } as never
        }
        value={undefined}
        onChange={() => undefined}
      />
    </LanguageProvider>,
  );

it("asks nothing and allows no approval before the projects are known", () => {
  expect(projectsKnown({ data: undefined })).toBe(false);
  const loading = show({});
  expect(loading).toContain("Loading your projects");
  expect(loading).not.toContain("radio");
  const failed = show({ isError: true });
  expect(failed).toContain('role="alert"');
  expect(failed).toContain("could not be loaded");
  expect(failed).toContain("Try again");
  expect(failed).not.toContain("radio");
});

it("shows the question once they are, and none where groups are off", () => {
  expect(projectsKnown({ data })).toBe(true);
  expect(show({ data })).toContain("radio");
  const off = { ...data, enforced: false };
  expect(projectsKnown({ data: off })).toBe(true);
  expect(show({ data: off })).toBe("");
});

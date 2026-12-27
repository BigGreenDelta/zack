import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { useScope } from "../keyboard/registry";
import { TaskPage } from "./TaskPage";

const query = vi.hoisted(() => ({
  isFetching: true,
  isFetchedAfterMount: false,
}));
vi.mock("./queries", () => ({ useTask: () => query }));
vi.mock("./TaskPanel", () => ({ PanelBody: () => null }));
vi.mock("../keyboard/registry", () => ({ useScope: vi.fn() }));
vi.mock("@tanstack/react-router", () => ({ useSearch: () => ({}) }));

it("guards typing on entry and allows shortcuts during later refreshes", () => {
  renderToStaticMarkup(<TaskPage taskRef="Z-7" />);
  expect(useScope).toHaveBeenLastCalledWith("modal", true);
  query.isFetchedAfterMount = true;
  renderToStaticMarkup(<TaskPage taskRef="Z-7" />);
  expect(useScope).toHaveBeenLastCalledWith("modal", false);
});

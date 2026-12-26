import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { useWikiActions } from "./actions";

const { op, workspace } = vi.hoisted(() => ({
  workspace: { language: "de" },
  op: vi.fn(async () => ({ id: "page-id", slug: "neue-seite" })),
}));
vi.mock("../shell/data", () => ({
  useWorkspaceLanguage: () => workspace.language,
}));
vi.mock("../lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/api")>()),
  op,
}));
vi.mock("@tanstack/react-query", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-query")>()),
  useQueryClient: () => ({
    getQueryData: () => [],
    invalidateQueries: async () => {},
  }),
}));
vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => vi.fn(),
}));

const ready = vi.fn<(actions: ReturnType<typeof useWikiActions>) => void>();
function CaptureActions() {
  ready(useWikiActions());
  return null;
}

it("writes the original untitled payload in English and retains explicitly typed titles", async () => {
  renderToStaticMarkup(
    <LanguageProvider language="en">
      <CaptureActions />
    </LanguageProvider>,
  );
  const [actions] = ready.mock.calls[0];
  await actions.create({ open: false });
  await actions.create({ title: "Aster field notes", open: false });
  expect(op).toHaveBeenNthCalledWith(
    1,
    "doc.create",
    expect.objectContaining({ title: "Neue Seite", slug: "neue-seite" }),
  );
  expect(op).toHaveBeenNthCalledWith(2, "draft.save", {
    kind: "page",
    id: "page-id",
    firstPublication: true,
    replaces: "",
    revision: null,
    text: "",
  });
  expect(op).toHaveBeenNthCalledWith(
    3,
    "doc.create",
    expect.objectContaining({
      title: "Aster field notes",
      slug: "aster-field-notes",
    }),
  );
});

it("gives an untitled page in an English workspace an English address", async () => {
  workspace.language = "en";
  op.mockClear();
  ready.mockClear();
  renderToStaticMarkup(
    <LanguageProvider language="en">
      <CaptureActions />
    </LanguageProvider>,
  );
  await ready.mock.calls[0][0].create({ open: false });
  expect(op).toHaveBeenCalledWith(
    "doc.create",
    expect.objectContaining({ title: "New page", slug: "new-page" }),
  );
});

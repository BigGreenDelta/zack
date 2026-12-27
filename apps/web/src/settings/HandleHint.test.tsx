import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LanguageProvider } from "../i18n";
import { HandleHint } from "./HandleHint";

vi.mock("../shell/data", () => ({
  useMe: () => ({ id: "me" }),
  useActors: () => ({
    aliases: [
      { handle: "pip", ownerId: "me" },
      { handle: "jay", ownerId: "someone" },
    ],
  }),
}));

const hint = (handle: string) =>
  renderToStaticMarkup(
    <LanguageProvider language="en">
      <HandleHint handle={handle} />
    </LanguageProvider>,
  );

it("warns only when reclaiming a former handle of my own agent", () => {
  expect(hint("pip")).toContain("Messages to @pip will now reach you");
  expect(hint("jay")).toBe(hint("unused"));
  expect(hint("unused")).toContain("How others mention you");
});

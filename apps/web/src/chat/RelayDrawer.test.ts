import { describe, expect, it } from "vitest";
import { moveDraft } from "./RelayDrawer";

describe("moveDraft", () => {
  it("moves a draft typed under @handle to the canonical DM", () => {
    expect(moveDraft({ "@jp": "hallo" }, "@jp", "dm:a:b")).toEqual({
      "dm:a:b": "hallo",
    });
  });

  it("keeps both drafts when the canonical DM already had one", () => {
    const next = moveDraft(
      { "@jp": "neu getippt", "dm:a:b": "von vorhin", "room:team": "x" },
      "@jp",
      "dm:a:b",
    );
    expect(next).toEqual({
      "dm:a:b": "von vorhin\n\nneu getippt",
      "room:team": "x",
    });
    expect(next["@jp"]).toBeUndefined();
  });

  it("leaves everything as it is when there is nothing to move", () => {
    const drafts = { "dm:a:b": "von vorhin" };
    expect(moveDraft(drafts, "@jp", "dm:a:b")).toBe(drafts);
    expect(moveDraft(drafts, "dm:a:b", "dm:a:b")).toBe(drafts);
  });
});

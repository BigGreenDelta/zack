import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

// A drawer captures the pointer on a mouse press outside Drawer.Content, and
// the click on a list row or a fold in it is lost.
it("wraps what every drawer holds, so a mouse click in it arrives", () => {
  for (const file of ["Dialog.tsx", "../wiki/WikiLayout.tsx"]) {
    const source = readFileSync(new URL(file, import.meta.url), "utf8");
    const drawers = source.split("<Drawer.Popup").slice(1);
    expect(drawers.length, file).toBeGreaterThan(0);
    for (const drawer of drawers)
      expect(drawer.split("</Drawer.Popup>")[0], file).toContain(
        "<SheetContent>",
      );
  }
});

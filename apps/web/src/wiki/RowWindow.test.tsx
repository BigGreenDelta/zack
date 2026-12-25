import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { EndsEarly } from "./EndsEarly";
import { RowWindow } from "./RowWindow";

const show = (count: number, keep: string[] = []) =>
  renderToStaticMarkup(
    <RowWindow
      rows={Array.from({ length: count }, (_, i) => `row-${i}`)}
      rowKey={(row) => row}
      render={(row) => <p key={row}>{row}</p>}
      scroller="main"
      height={[30, 44]}
      keep={keep}
    />,
  );
const rows = (html: string) => html.match(/<p>/g)?.length ?? 0;
const spaces = (html: string) =>
  [...html.matchAll(/height:(\d+)px/g)].map(([, height]) => Number(height));

it("draws a short list whole", () => {
  expect(rows(show(80))).toBe(80);
  expect(spaces(show(80))).toEqual([]);
});

it("draws only what is in view of a long list, as high as the whole", () => {
  const html = show(1400);
  expect(rows(html)).toBeGreaterThan(20);
  expect(rows(html)).toBeLessThan(80);
  // One pixel between the rows, and one before each space.
  expect(spaces(html)).toEqual([(1400 - rows(html)) * 31 - 1]);
});

it("keeps the focused row, in its place", () => {
  const html = show(1400, ["row-1000", "not-there"]);
  expect(html).toContain("<p>row-1000</p>");
  const drawn = rows(html);
  expect(spaces(html)).toEqual([(1000 - (drawn - 1)) * 31 - 1, 399 * 31 - 1]);
});

it("says where a list ends early, and nothing where it does not", () => {
  const text = (shown: number, of?: number) =>
    renderToStaticMarkup(
      <LanguageProvider language="en">
        <EndsEarly shown={shown} of={of} />
      </LanguageProvider>,
    );
  expect(text(12, 88)).toContain("12 of 88 pages");
  expect(text(20)).toContain("Only the first 20 results");
  expect(text(5, 5)).toBe("");
});

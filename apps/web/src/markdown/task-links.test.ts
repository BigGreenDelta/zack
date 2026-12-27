import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { renderStored } from "./StaticText";
import { taskLinks } from "./task-links";

const refs = [{ ref: "HOME-12", num: 42, key: "YARD-3" }];

it("links only visible prose in a comment, leaving code and existing links alone", () => {
  const source =
    "See **HOME-12**, HIDDEN-12, @HOME-12, `HOME-12` and [HOME-12](https://example.test).\n\n```\nHOME-12\n```";
  const html = renderToStaticMarkup(renderStored(source, "en", false, refs));
  expect(html.match(/href="\/tasks\/YARD-3"/g)).toHaveLength(1);
  expect(html).toContain("<strong>YARD-3</strong></a>");
  expect(html).toContain(">HOME-12</a>");
  expect(html).not.toContain("/tasks/HIDDEN-12");
  expect(renderToStaticMarkup(renderStored(source, "en"))).not.toContain(
    "/tasks/",
  );
});

it("keeps a wiki page with the same slug and supports explicit task links", () => {
  const text =
    "[[home-12]] [[task:HOME-12]] (Home-12) [[project:home-12]] [[guide|HOME-12]] https://example.test/HOME-12";
  const links = [...taskLinks(refs, ["home-12"])(text)];
  expect(links.map(({ from, to }) => text.slice(from, to))).toEqual([
    "HOME-12",
    "Home-12",
  ]);
  expect(links.map((link) => link.href)).toEqual([
    "/tasks/YARD-3",
    "/tasks/YARD-3",
  ]);
});

it("leaves addresses alone even when the same key is visible in prose", () => {
  const text =
    "foo.HOME-12 HOME-12@x.test HOME-12.test https://x.test/?q=HOME-12 www.x.test/?q=HOME-12 See HOME-12.";
  const links = [...taskLinks(refs, [])(text)];
  expect(links.map(({ from }) => from)).toEqual([text.lastIndexOf("HOME-12")]);
  const html = renderToStaticMarkup(renderStored(text, "en", false, refs));
  expect(html.match(/href="\/tasks\/YARD-3"/g)).toHaveLength(1);
});

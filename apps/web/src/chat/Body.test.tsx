import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { Body } from "./RelayDrawer";

vi.mock("../shell/shell-state", () => ({ useOpenTask: () => vi.fn() }));

it("only makes buttons for visible task references in chat prose", () => {
  const body =
    "UTF-8 COVID-19 ISO-9001 @max-2 gpt-6 https://x.test/?q=HOME-12 Z-12 HOME-12";
  const taskRefs = ["Z-12", "HOME-12"].map((ref) => ({
    ref,
    num: 12,
    key: "HOME-12",
  }));
  const html = renderToStaticMarkup(<Body body={body} taskRefs={taskRefs} />);
  expect(html.match(/<button/g)).toHaveLength(2);
  expect(html.match(/>HOME-12<\/button>/g)).toHaveLength(2);
  expect(html).toContain(body.slice(0, body.indexOf("Z-12")));
  expect(renderToStaticMarkup(<Body body={body} />)).toContain(body);
});

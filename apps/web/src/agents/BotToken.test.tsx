import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { TokenEnd, TokenScope } from "./BotToken";

it.each([
  ["2099-03-08T10:05:00Z", "until"],
  ["2020-03-08T10:05:00Z", "ended on"],
])("shows the hour a token ends, not only the day (%s)", (expiresAt, word) => {
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <TokenEnd expiresAt={expiresAt} />
    </LanguageProvider>,
  );
  const time = new Date(expiresAt).toLocaleTimeString("en", {
    timeStyle: "short",
  });
  expect(html).toContain(word);
  expect(html).toContain(time);
});

it("says that the bot sees the names of keys", () => {
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <TokenScope value={90} onChange={() => {}} />
    </LanguageProvider>,
  );
  expect(html).toContain("names of the keys");
});

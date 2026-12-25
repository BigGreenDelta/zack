import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LanguageProvider } from "../i18n";
import { TokenEnd, TokenScope, tokenEndTime } from "./BotToken";

it.each([
  ["2099-03-08T10:05:00Z", "until 8 Mar 2099, 10:05 UTC"],
  ["2020-03-08T10:05:00Z", "ended on 8 Mar 2020, 10:05 UTC"],
])("shows the hour a token ends, not only the day (%s)", (expiresAt, text) => {
  // What the server sends names its zone; the browser then puts its own.
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <TokenEnd expiresAt={expiresAt} />
    </LanguageProvider>,
  );
  expect(html).toContain(text);
  const at = new Date(expiresAt);
  const hour = `${at.getHours()}`.padStart(2, "0");
  expect(tokenEndTime("en", expiresAt)).toMatch(new RegExp(`, ${hour}:05$`));
});

it("says that the bot sees the names of keys", () => {
  const html = renderToStaticMarkup(
    <LanguageProvider language="en">
      <TokenScope value={90} onChange={() => {}} />
    </LanguageProvider>,
  );
  expect(html).toContain("names of the keys");
});

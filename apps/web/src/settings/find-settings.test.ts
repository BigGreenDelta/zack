import { translator } from "@zack/i18n";
import { expect, it } from "vitest";
import { findSettings, sectionText, settingsFor } from "./find-settings";
import { memberSections, ownerSections } from "./section-ids";

const search = (language: "en" | "de", query: string, owner = true) =>
  findSettings(settingsFor(owner, translator(language)), query).map(
    ({ id }) => id,
  );

it.each([
  ["dark", "look"],
  ["sound", "sounds"],
  ["mail", "sign-in"],
  ["who can see", "groups"],
  ["bot", "telegram-bot"],
  ["password", "sign-in"],
  ["timezone", "telegram-hours"],
  ["log out", "sign-out"],
  ["budget", "background-ai"],
  ["hidden", "groups-projects"],
  ["admin", "groups"],
  ["role", "groups"],
  ["share", "groups"],
  ["everyone", "groups"],
])("finds %s in English", (query, id) => {
  expect(search("en", query)).toContain(id);
});

it.each([
  ["dunkel", "look"],
  ["Töne", "sounds"],
  ["mail", "sign-in"],
  ["wer sieht", "groups"],
  ["Bot", "telegram-bot"],
  ["Passwort", "sign-in"],
  ["Zeitzone", "telegram-hours"],
  ["abmelden", "sign-out"],
  ["Rolle", "groups"],
  ["freigeben", "groups"],
])("finds %s in German", (query, id) => {
  expect(search("de", query)).toContain(id);
});

it("puts a title before a word that only describes something", () => {
  expect(search("en", "groups")[0]).toBe("groups");
  expect(search("en", "language")[0]).toBe("language");
  expect(search("en", "telegram bot")[0]).toBe("telegram-bot");
});

it("finds nothing for nonsense", () => {
  expect(search("en", "xqzzv")).toEqual([]);
});

it("offers a member only what a member has", () => {
  const mine = settingsFor(false, translator("en"));
  expect(new Set(mine.map(({ section }) => section))).toEqual(
    new Set(memberSections),
  );
  expect(mine.map(({ id }) => id)).not.toContain("workspace-language");
  expect(search("en", "who can see", false)).toEqual([]);
});

it("finds every section, by its name, in both languages", () => {
  for (const section of [...memberSections, ...ownerSections])
    for (const language of ["en", "de"] as const) {
      const t = translator(language);
      const found = findSettings(
        settingsFor(true, t),
        t(sectionText[section].title),
      );
      expect(
        found.map((item) => item.section),
        `${section} ${language}`,
      ).toContain(section);
    }
  const ids = settingsFor(true, translator("en")).map(({ id }) => id);
  expect(new Set(ids).size).toBe(ids.length);
});

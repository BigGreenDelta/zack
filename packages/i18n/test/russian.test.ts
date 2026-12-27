import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import { compile, emitRust } from "../src/compile.ts";
import {
  formatClock,
  formatDate,
  formatDayMonth,
  formatDuration,
  formatMoney,
  formatNumber,
  formatRelative,
  languages,
  matchLanguage,
  resolveLanguage,
  t,
} from "../src/index.ts";
import { helpers } from "../src/runtime.ts";
import { emitTranslation, translate } from "../src/translation.ts";

const demo = {
  demo: {
    "demo.count": {
      en: "{count, plural, one {# task} other {# tasks}} for {name}",
      de: "{count, plural, one {# Aufgabe} other {# Aufgaben}} für {name}",
    },
    "demo.kind": {
      en: "{kind, select, idea {Idea} other {Task}}",
      de: "{kind, select, idea {Idee} other {Aufgabe}}",
    },
    "demo.title": { en: "Title", de: "Titel" },
  },
};
const messages = compile(demo);
const forms = "one {# задача} few {# задачи} many {# задач} other {# задачи}";
const read = (texts: Record<string, string>) =>
  translate(messages, { demo: texts });

/** The generated file as a table, the way the apps load it. */
function table(texts: Record<string, string>) {
  const source = emitTranslation(messages, read(texts))
    ["ru.ts"].replace(/^import .*$/gm, "")
    .replace(/h: Helpers/g, "h")
    .replace(/p: \{[^}]*\}/g, "p")
    .replace(/export const/g, "const");
  return new Function("helpers", `${source}; return ru(helpers("ru"));`)(
    helpers,
  ) as Record<string, string | ((p: object) => string)>;
}
const say = (entry: unknown, params: object) =>
  (entry as (p: object) => string)(params);

describe("Russian texts", () => {
  it.each([
    [0, "0 задач"],
    [1, "1 задача"],
    [2, "2 задачи"],
    [5, "5 задач"],
    [11, "11 задач"],
    [21, "21 задача"],
    [22, "22 задачи"],
    [112, "112 задач"],
    [1200, "1\u00a0200 задач"],
    [1.5, "1,5 задачи"],
  ])("counts %s", (count, text) => {
    const ru = table({ "demo.count": `{count, plural, ${forms}}: {name}` });
    expect(say(ru["demo.count"], { count, name: "Мия" })).toBe(`${text}: Мия`);
  });

  it("answers in English, with English plurals, where Russian is missing", () => {
    const ru = table({ "demo.title": "Название" });
    expect(ru["demo.title"]).toBe("Название");
    expect(say(ru["demo.count"], { count: 21, name: "Mia" })).toBe(
      "21 tasks for Mia",
    );
    expect(say(ru["demo.kind"], { kind: "idea" })).toBe("Idea");
  });

  it.each([
    [{ "demo.gone": "Нет" }, /demo\.gone.*no such key/],
    [{ "demo.title": " " }, /no text/],
    [{ "demo.title": "{name}" }, /placeholder "name" differs/],
    [
      { "demo.count": `{count, plural, ${forms}}` },
      /placeholder "name" differs/,
    ],
    [{ "demo.count": "{count} {name}" }, /placeholder "count" differs/],
    [
      { "demo.count": "{count, plural, one {#} other {#}} {name}" },
      /needs one, few, many and other.*no few, many/,
    ],
    [
      {
        "demo.count":
          "{count, plural, one {Задача} few {# задачи} many {# задач} other {# задачи}} {name}",
      },
      /also 21 and 31/,
    ],
    [
      { "demo.kind": "{kind, select, task {Задача} other {Идея}}" },
      /select branches differ/,
    ],
    [{ "demo.title": "Привет {" }, /demo\.title/],
  ])("refuses %j", (texts, problem) => {
    expect(() => read(texts as Record<string, string>)).toThrow(problem);
  });

  it("takes a plural that is the same for every number, and =1 for one alone", () => {
    expect(() =>
      read({
        "demo.count":
          "{count, plural, =1 {Задача} one {# задача} few {# задачи} many {# задач} other {# задачи}} {name}",
      }),
    ).not.toThrow();
    expect(() =>
      read({ "demo.count": "Задач: {count, plural, other {#}} {name}" }),
    ).not.toThrow();
  });

  it("refuses a key in the wrong file", () => {
    expect(() =>
      translate(messages, { other: { "demo.title": "Название" } }),
    ).toThrow(/belongs in demo\.json/);
  });

  it("leaves the desktop app at English and German", () => {
    expect(emitRust(messages)).not.toMatch(/Lang::Ru/);
    expect(() =>
      compile({
        demo: { "demo.a": { en: "a", de: "a", ru: "а" } as never },
      }),
    ).toThrow(/unknown language "ru"/);
  });
});

describe("a Russian reader", () => {
  it("has a text for every key, and never one of German's own", () => {
    expect(languages).toEqual(["en", "de", "ru"]);
    expect(t("ru", "dates.tomorrow")).toBe("Завтра");
    expect(t("ru", "login.title")).not.toBe(t("de", "login.title"));
  });

  it("downloads one language in the browser", async () => {
    vi.resetModules();
    const browser = await import("../src/tables.browser.ts");
    await browser.loadLanguage("ru");
    expect(browser.tables.ru["dates.tomorrow"]).toBe("Завтра");
    expect(browser.tables.en["dates.tomorrow"]).toBeUndefined();
    expect(browser.tables.de["dates.tomorrow"]).toBeUndefined();
  });

  it("is resolved in the same order as the others", () => {
    expect(resolveLanguage({ forced: "ru", own: "de" })).toBe("ru");
    expect(resolveLanguage({ own: "ru", workspace: "de", browser: "de" })).toBe(
      "ru",
    );
    expect(resolveLanguage({ workspace: "ru", browser: "de" })).toBe("ru");
    expect(
      resolveLanguage({
        workspace: "auto",
        browser: "ru-RU,ru;q=0.9,de;q=0.8",
      }),
    ).toBe("ru");
    expect(matchLanguage("ru_RU.UTF-8")).toBe("ru");
    expect(matchLanguage("uk, ru;q=0.5, de;q=0.4")).toBe("ru");
  });

  it("reads dates, times and numbers in Russian form", () => {
    const day = new Date("2026-12-27T12:05:00Z");
    expect(formatDate("ru", day, { day: "numeric", month: "long" })).toBe(
      "27 декабря",
    );
    expect(formatDate("ru", day, { day: "2-digit", month: "2-digit" })).toBe(
      "27.12",
    );
    expect(formatDayMonth("ru", day)).toBe("27 дек.");
    expect(formatClock("ru", new Date(2026, 11, 27, 14, 30))).toBe("14:30");
    expect(formatNumber("ru", 1200)).toBe("1\u00a0200");
    expect(formatMoney("ru", 123450)).toBe("1\u00a0234,50\u00a0€");
    expect(formatRelative("ru", -5, "minute")).toBe("5 минут назад");
  });
});

it("writes a length of work with Russian units", () => {
  expect(formatDuration("ru", 90)).toBe("1 ч 30 мин");
  expect(formatDuration("ru", 45)).toBe("45 мин");
  expect(formatDuration("ru", 120)).toBe("2 ч");
});

it("keeps to the glossary where a mistake is easy to spot", () => {
  const folder = new URL("../messages-ru/", import.meta.url);
  const wrong = readdirSync(folder).flatMap((file) =>
    Object.entries(
      JSON.parse(readFileSync(new URL(file, folder), "utf8")) as Record<
        string,
        string
      >,
    ).filter(([, text]) =>
      // A space before the dots, a long dash, "вы", a name that needs a case.
      /\s…|[\u2013\u2014]|(?<!\p{L})(?:вы|вас|вам|вами|ваш\p{L}*)(?!\p{L})|от имени \{/iu.test(
        text,
      ),
    ),
  );
  expect(wrong).toEqual([]);
  expect(t("ru", "taskHandover.forOwner", { owner: "Мира" })).toBe(
    "поручение: Мира",
  );
});

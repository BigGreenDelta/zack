import { expect, it } from "vitest";
import { formatAiDollars, formatBudgetValue } from "../src/inbox-copy.ts";
import { languageHint } from "../src/language.ts";
import {
  builtInPlaybookIn,
  resolvePlaybookForLanguage,
} from "../src/ops/playbooks-builtin.ts";
import { datesInText, parseNaturalDate } from "../src/time/parse-date-pure.ts";
import { parseTimePhrase } from "../src/time/phrase.ts";

// A Sunday.
const now = new Date("2026-12-27T10:00:00Z");
const read = (text: string, locale: "ru" | "de" | "en" = "ru") =>
  parseNaturalDate(text, { now, tz: "Europe/Berlin", locale });

it.each([
  ["Смета завтра", "2026-12-28", null, "Смета"],
  ["Смета на послезавтра", "2026-12-29", null, "Смета"],
  ["в пятницу в 14:00 созвон", "2027-01-01", "14:00", "созвон"],
  ["Созвон в среду в 9 утра", "2026-12-30", "09:00", "Созвон"],
  ["Отчёт к четвергу", "2026-12-31", null, "Отчёт"],
  ["пт", "2027-01-01", null, ""],
  ["среда", "2026-12-30", null, ""],
  ["Оплатить до 15 января", "2027-01-15", null, "Оплатить"],
  ["27 декабря 2027 года", "2027-12-27", null, ""],
  ["Сдать через 2 недели", "2027-01-10", null, "Сдать"],
  ["через неделю", "2027-01-03", null, ""],
  ["на следующей неделе в среду", "2026-12-30", null, ""],
  ["31.12", "2026-12-31", null, ""],
  ["до 31.12", "2026-12-31", null, ""],
  [" 31.12 в 18:00 ", "2026-12-31", "18:00", ""],
  ["31.12 18:00", "2026-12-31", "18:00", ""],
  ["до 31.12.", "2026-12-31", null, ""],
  ["Сдать отчёт до 31.12.", "2026-12-31", null, "Сдать отчёт"],
  ["Сдать отчёт 31 декабря", "2026-12-31", null, "Сдать отчёт"],
  ["завтра в 7 вечера", "2026-12-28", "19:00", ""],
  ["Смета пт", "2027-01-01", null, "Смета"],
  ["Отчёт вт", "2026-12-29", null, "Отчёт"],
  ["Созвон пт 14:00", "2027-01-01", "14:00", "Созвон"],
  ["Созвон 14:00 пт", "2027-01-01", "14:00", "Созвон"],
  ["Лампа 60 Вт в пятницу", "2027-01-01", null, "Лампа 60 Вт"],
  ["Созвон в 3 часа дня", "2026-12-27", "15:00", "Созвон"],
  ["Созвон в 3:00", "2026-12-27", "03:00", "Созвон"],
  ["Созвон в 3:30 дня", "2026-12-27", "15:30", "Созвон"],
  ["Созвон завтра в 3 дня", "2026-12-28", "15:00", "Созвон"],
  ["Созвон в 3 дня завтра", "2026-12-28", "15:00", "Созвон"],
  ["Созвон в пятницу, в 3 дня", "2027-01-01", "15:00", "Созвон"],
  ["Созвон 31.12. в 3 дня", "2026-12-31", "15:00", "Созвон"],
  ["Созвон в 3 дня 31.12.", "2026-12-31", "15:00", "Созвон"],
  ["Созвон в 3 дня, 31.12.2026", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 31.12 в 3 дня", "2026-12-31", "15:00", "Созвон"],
  ["Созвон в 3 дня 31.12", "2026-12-31", "15:00", "Созвон"],
  ["Созвон на 31.12 в 3 дня", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 31.12 в 15:00", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 31.12 15:00", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 9:00 31.12", "2026-12-31", "09:00", "Созвон"],
  ["Созвон 31.12, в 15:00", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 31.12 в 5 дня", "2026-12-31", "17:00", "Созвон"],
  ["Созвон 31.12 в 3 часа дня", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 5.01 в 9 утра", "2027-01-05", "09:00", "Созвон"],
  ["Созвон в 15:00 31.12", "2026-12-31", "15:00", "Созвон"],
  ["в 15:00 31.12 созвон", "2026-12-31", "15:00", "созвон"],
  ["Созвон в 5 дня 31.12", "2026-12-31", "17:00", "Созвон"],
  ["Созвон 31.12.2026 в 15:00", "2026-12-31", "15:00", "Созвон"],
  ["Созвон 31.12.26 в 15:00", "2026-12-31", "15:00", "Созвон"],
  ["Созвон в 15:00 31.12.2026", "2026-12-31", "15:00", "Созвон"],
  ["Созвон в 15:00 31.12.26", "2026-12-31", "15:00", "Созвон"],
  ["Созвон завтра в 15:00 31.12", "2026-12-28", "15:00", "Созвон 31.12"],
  ["Созвон 31.02 в 15:00", "2026-12-27", "15:00", "Созвон 31.02"],
  ["Созвон 45.12 в 15:00", "2026-12-27", "15:00", "Созвон 45.12"],
  ["Версия 2.5 в 15:00", "2026-12-27", "15:00", "Версия 2.5"],
  ["Версия 2.10 в 15:00", "2026-12-27", "15:00", "Версия 2.10"],
  ["Релиз 2.10.1 в 15:00", "2026-12-27", "15:00", "Релиз 2.10.1"],
  [
    "Обновить Postgres до 18.02 в 15:00",
    "2026-12-27",
    "15:00",
    "Обновить Postgres до 18.02",
  ],
  ["Созвон tomorrow в 3 дня", "2026-12-28", "15:00", "Созвон"],
  ["Созвон в 3 дня morgen", "2026-12-28", "15:00", "Созвон"],
  ["Созвон Freitag в 3 дня", "2027-01-01", "15:00", "Созвон"],
  ["Тренировка 2 четверг", "2026-12-31", null, "Тренировка 2"],
  ["Урок 5 понедельник", "2026-12-28", null, "Урок 5"],
  ["Встреча 31.12 чт", "2026-12-31", null, "Встреча 31.12"],
  ["Созвон в 5 дня", "2026-12-27", "17:00", "Созвон"],
  [
    "Уложиться в 3 дня до конца недели",
    "2027-01-01",
    null,
    "Уложиться в 3 дня",
  ],
])("reads %s", (text, date, time, rest) => {
  const { match, cleanText } = read(text);
  expect([match?.date, match?.time, cleanText]).toEqual([date, time, rest]);
  expect(text.slice(match?.start, match?.end)).toBe(match?.raw);
});

it("reads what repeats and names it in Russian", () => {
  expect(read("каждую пятницу в 10:00 планёрка")).toMatchObject({
    cleanText: "планёрка",
    match: {
      label: "Каждую пятницу, 10:00",
      recurrence: { weekdays: [5], everyWeeks: 1, time: "10:00" },
    },
  });
  expect(read("каждые 2 недели в среду").match).toMatchObject({
    label: "Раз в 2 недели (Ср)",
    recurrence: { weekdays: [3], everyWeeks: 2 },
  });
  expect(read("по будням").match?.label).toBe("По будням");
});

it("labels a day the Russian way", () => {
  expect(read("завтра").match?.label).toBe("Завтра");
  expect(read("послезавтра").match?.label).toBe("Послезавтра");
  expect(read("1 января").match?.label).toBe("Пт, 1 янв.");
  expect(read("5 марта").match?.label).toBe("5 марта 2027");
});

it.each([
  "Поднять тестовую среду",
  "Версия 2.10.1",
  "Версия 2.10",
  "Выпустить версию 2.10",
  "Release version 2.10",
  "Обновить Postgres до 18.02",
  "Снизить цену до 9.05",
  "2.10 выпустить",
  "Работа на 5 часов",
  "Сделать 3 дня подряд",
  "Купить лампу 60 Вт",
  "Блок питания на 750 Вт",
  "Лампа 2.5 Вт",
  "Зарядка 65 Вт для ноутбука",
  "Шрифт 12 пт",
  "Уложиться в 3 дня",
  "Уложиться в 22 дня",
  "Обновить Postgres до 18.02 в 3 дня",
  "Выпустить версию 2.10 в 3 дня",
  "Версия 2.10.1 в 3 дня",
  "Отпуск на 3 дня",
  "Отель на 2 ночи",
])("leaves %s alone", (text) => {
  for (const locale of ["ru", "de", "en"] as const)
    expect(read(text, locale)).toMatchObject({ cleanText: text, match: null });
});

it("reads other languages as before for a Russian reader", () => {
  expect(read("tomorrow").match).toMatchObject({
    date: "2026-12-28",
    label: "Завтра",
  });
  expect(read("Рейс 31.12", "en").match).toBeNull();
  expect(read("Рейс 31.12 в 3 дня", "en").match).toBeNull();
  for (const locale of ["de", "en"] as const)
    expect(read("Рейс 31.12 в 15:00", locale)).toMatchObject({
      cleanText: "Рейс 31.12",
      match: { date: "2026-12-27", time: "15:00" },
    });
  expect(read("Call 31.12 15:00")).toMatchObject({
    cleanText: "Call 31.12",
    match: { date: "2026-12-27", time: "15:00" },
  });
});

it("lets a Russian message name a deadline", () => {
  expect([...datesInText("Поставь срок на завтра", "2026-12-27")]).toEqual([
    "2026-12-28",
  ]);
});

it.each([
  ["2ч вчера Смета", { day: "2026-12-26", seconds: 7200, text: "Смета" }],
  ["25.12 3ч отчёт", { day: "2026-12-25", seconds: 10800, text: "отчёт" }],
  ["25.12 с 9 до 11 отчёт", { day: "2026-12-25", start: "09:00" }],
  ["3ч версия 2.10", { dayNamed: false, text: "версия 2.10" }],
  ["с 9 до 11 созвон", { start: "09:00", end: "11:00", text: "созвон" }],
  ["с 9:30 ревью", { start: "09:30", since: true, text: "ревью" }],
  ["полтора часа в пятницу вёрстка", { day: "2026-12-25", seconds: 5400 }],
  ["суббота 30 мин почта", { day: "2026-12-26", seconds: 1800, text: "почта" }],
  ["2h gestern Angebot", { day: "2026-12-26", seconds: 7200, text: "Angebot" }],
])("reads the time phrase %s", (text, wanted) => {
  expect(parseTimePhrase(text, "2026-12-27")).toMatchObject(wanted);
});

it("writes money and hours without German or English signs in the wrong place", () => {
  expect(formatAiDollars(1_500_000, "ru")).toBe("1,50 $");
  expect(formatAiDollars(1_500_000, "en")).toBe("$1.50");
  expect(formatBudgetValue("money", 123450, "EUR", "ru")).toBe(
    "1\u00a0234,50\u00a0€",
  );
});

it("knows the language cookie of a Russian sign-in page", () => {
  const headers = (cookie: string) =>
    new Headers({ cookie, "accept-language": "de" });
  expect(languageHint(headers("a=1; zack_lang=ru"))).toBe("ru");
  expect(languageHint(headers("zack_lang=de; zack_lang_force=ru"))).toBe("ru");
});

it("shows a built-in playbook in the reader's language, however it was stored", () => {
  const slug = "landingpage-test";
  const stored = (language: "en" | "de" | "ru") => {
    const playbook = builtInPlaybookIn(slug, language);
    if (!playbook) throw new Error("No such playbook.");
    return { ...playbook, builtIn: true };
  };
  for (const from of ["en", "de", "ru"] as const)
    for (const to of ["en", "de", "ru"] as const)
      expect(resolvePlaybookForLanguage(stored(from), to)).toEqual(stored(to));
  expect(
    resolvePlaybookForLanguage({ ...stored("ru"), name: "Своё" }, "de").name,
  ).toBe("Своё");
});

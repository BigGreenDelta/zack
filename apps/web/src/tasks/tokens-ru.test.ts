import { parseNaturalDate } from "@zack/core/parse-date";
import { expect, it } from "vitest";
import { snoozeAt } from "../inbox/Snooze";
import { dateInTitle } from "./tokens";

const now = new Date("2026-12-27T10:00:00Z");
const read = (title: string, locale: "ru" | "de" | "en" = "ru") => {
  const found = dateInTitle(
    title,
    parseNaturalDate(title, { now, tz: "Europe/Berlin", locale }),
    { handles: [], projects: [] },
  );
  return found && [found.date, found.title];
};

it.each([
  "Выпустить версию 2.10",
  "Release version 2.10",
  "Обновить Postgres до 18.02",
  "Снизить цену до 9.05",
  "Купить лампу 60 Вт",
  "Блок питания на 750 Вт",
  "Лампа 2.5 Вт",
  "Зарядка 65 Вт для ноутбука",
  "Шрифт 12 пт",
  "Уложиться в 3 дня",
])("keeps the number in the title %s", (title) => {
  for (const locale of ["ru", "de", "en"] as const)
    expect(read(title, locale)).toBeNull();
});

it("takes a day written out of a Russian title", () => {
  expect(read("Сдать отчёт до 31.12.")).toEqual(["2026-12-31", "Сдать отчёт"]);
  expect(read("Сдать отчёт 31 декабря")).toEqual(["2026-12-31", "Сдать отчёт"]);
});

it("snoozes until a day typed without its last dot", () => {
  const at = snoozeAt("31.12", "ru", now) as Date;
  expect([at.getDate(), at.getMonth(), at.getHours()]).toEqual([31, 11, 9]);
});

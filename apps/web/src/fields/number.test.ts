import { formatNumber, type Language } from "@zack/i18n";
import { expect, it } from "vitest";
import { isStarted, shownNumber, typedNumber } from "./number";

/** The input as FieldControl drives it: every key goes through the value. */
function field(value: number | null = null, language: Language = "en") {
  let typed = shownNumber("", value, language);
  const set = (input: string) => {
    const text = input.trim();
    if (!isStarted(text, language)) return;
    typed = text;
    value = typedNumber(text, language);
  };
  const state = () => ({ text: shownNumber(typed, value, language), value });
  return {
    type(keys: string) {
      for (const key of keys) set(state().text + key);
      return state();
    },
    back(times: number) {
      for (let i = 0; i < times; i++) set(state().text.slice(0, -1));
      return state();
    },
    reset(next: number | null) {
      value = next;
      return state();
    },
  };
}

it("keeps a number typed key by key", () => {
  for (const [keys, value] of [
    ["12.05", 12.05],
    ["-12.050", -12.05],
    ["0.5", 0.5],
    [".5", 0.5],
    ["12,05", 12.05],
    ["-0,050", -0.05],
    ["1000", 1000],
    ["1.5e-3", 0.0015],
  ] as const)
    for (const language of ["en", "de"] as const)
      if (!(language === "de" && keys === "-12.050"))
        expect(field(null, language).type(keys)).toEqual({ text: keys, value });
});

it("clears the value when everything is deleted, then takes a new one", () => {
  const input = field(12.05);
  expect(input.back(2)).toEqual({ text: "12.", value: 12 });
  expect(input.back(3)).toEqual({ text: "", value: null });
  expect(input.type("7,0")).toEqual({ text: "7,0", value: 7 });
});

it("takes no other keys and has no value before the first digit", () => {
  expect(field().type("1x2 €.3.4")).toEqual({ text: "12.34", value: 12.34 });
  expect(field().type("-")).toEqual({ text: "-", value: null });
});

it("follows a value that changes from outside", () => {
  const input = field();
  input.type("12.0");
  expect(input.reset(3)).toEqual({ text: "3", value: 3 });
  expect(input.reset(null)).toEqual({ text: "", value: null });
});

it("reads thousands the way the page shows them", () => {
  for (const [language, keys, value] of [
    ["en", "1,250", 1250],
    ["en", "-1,250,000.5", -1250000.5],
    ["en", "0,125", 0.125],
    ["en", "1250,500", 1250.5],
    ["en", "1.250", 1.25],
    ["de", "1.250", 1250],
    ["de", "-1.250.000,5", -1250000.5],
    ["de", "0.125", 0.125],
    ["de", "1,250", 1.25],
  ] as const)
    expect(field(null, language).type(keys)).toEqual({ text: keys, value });
  for (const language of ["en", "de"] as const)
    for (const value of [1250, -98765.25, 1.125, 1234567])
      expect(typedNumber(formatNumber(language, value), language)).toBe(value);
});

it("starts from a stored number with the page's decimal sign", () => {
  const input = field(1.1255, "de");
  expect(input.back(0)).toEqual({ text: "1,1255", value: 1.1255 });
  expect(input.back(1)).toEqual({ text: "1,125", value: 1.125 });
  expect(field(1250, "de").back(0)).toEqual({ text: "1250", value: 1250 });
});

it("has no value for thousands that are not complete", () => {
  expect(field().type("1,250,00")).toEqual({ text: "1,250,00", value: null });
  expect(field().type("1,25.5")).toEqual({ text: "1,25.5", value: null });
});

it("refuses the key that would make a number endless", () => {
  expect(field().type("1e400")).toEqual({ text: "1e40", value: 1e40 });
  expect(isStarted("1e400", "en")).toBe(false);
  expect(isStarted("-1e400", "de")).toBe(false);
});

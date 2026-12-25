import { expect, it } from "vitest";
import { isStarted, shownNumber, typedNumber } from "./number";

/** The input as FieldControl drives it: every key goes through the value. */
function field(value: number | null = null) {
  let typed = String(value ?? "");
  const set = (input: string) => {
    const text = input.trim();
    if (!isStarted(text)) return;
    typed = text;
    value = typedNumber(text);
  };
  const state = () => ({ text: shownNumber(typed, value), value });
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
    expect(field().type(keys)).toEqual({ text: keys, value });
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
  expect(isStarted("1,200.50")).toBe(false);
});

it("follows a value that changes from outside", () => {
  const input = field();
  input.type("12.0");
  expect(input.reset(3)).toEqual({ text: "3", value: 3 });
  expect(input.reset(null)).toEqual({ text: "", value: null });
});

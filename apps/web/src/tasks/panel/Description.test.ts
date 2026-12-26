import { expect, it, vi } from "vitest";
import { ApiError } from "../../lib/api";
import { mapOffset } from "./Description";
import { textFields } from "./Editors";

const initial = "north\n\nsouth";
const mine = "N\n\nsouth";
const theirs = "north\n\nS";
const merged = "N\n\nS";
const stale = new ApiError("conflict", "Changed");

function panel() {
  const save = vi.fn(async (_text: string, _base: string) => {});
  const reload = vi.fn(async () => theirs);
  const failed = vi.fn();
  const fields = textFields(failed);
  const field = fields.field("body", initial, {
    multiline: true,
    save,
    reload,
  });
  fields.type("body", mine);
  return { fields, field, save, reload, failed };
}

it("rebases a dirty description on a live change and saves against it", async () => {
  const { fields, field, save } = panel();
  fields.receive("body", theirs);
  expect(field.draft).toBe(merged);
  expect(await fields.flush("body")).toBe(true);
  expect(save).toHaveBeenCalledWith(merged, theirs);
  expect(fields.edited()).toBe(false);
});

it("preserves typing during a rejected write and retries against the fresh body", async () => {
  const { fields, field, save, reload } = panel();
  save.mockRejectedValueOnce(stale);
  const result = fields.flush("body");
  fields.type("body", "Next\n\nsouth");
  expect(await result).toBe(true);
  expect(reload).toHaveBeenCalledOnce();
  expect(save).toHaveBeenLastCalledWith("Next\n\nS", theirs);
  expect(field.draft).toBe("Next\n\nS");
});

it("keeps a later change received while waiting for our own save", async () => {
  const { fields, field } = panel();
  const result = fields.flush("body");
  fields.receive("body", merged);
  fields.type("body", "Next\n\nsouth");
  expect(await result).toBe(true);
  expect(field.draft).toBe("Next\n\nS");
  expect(field.base).toBe(merged);
});

it.each([true, false])(
  "blocks writes until a choice, keep = %s",
  async (keep) => {
    const { fields, field, save } = panel();
    const changed = "new north\n\nsouth";
    fields.receive("body", changed);
    expect(field.conflict).toBe(true);
    expect(await fields.flush("body")).toBe(false);
    expect(save).not.toHaveBeenCalled();
    fields.choose("body", keep);
    expect(await fields.flush("body")).toBe(true);
    if (keep) expect(save).toHaveBeenCalledWith(mine, changed);
    else expect(save).not.toHaveBeenCalled();
    expect(field.draft).toBe(keep ? mine : changed);
  },
);

it("stops retrying after four races", async () => {
  const { fields, field, save, reload, failed } = panel();
  save.mockRejectedValue(stale);
  let n = 0;
  reload.mockImplementation(async () => `north\n\n${++n}`);
  expect(await fields.flush("body")).toBe(false);
  expect(save).toHaveBeenCalledTimes(5);
  expect(failed).not.toHaveBeenCalled();
  expect(field.conflict).toBe(true);
});

it("keeps the caret on an unchanged line between two remote edits", () => {
  expect(
    mapOffset("ab\n\ntyping\n\ncd", "a longer line\n\ntyping\n\nD", 7),
  ).toBe(18);
});

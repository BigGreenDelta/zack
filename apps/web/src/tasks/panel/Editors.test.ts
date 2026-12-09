import { afterEach, describe, expect, it, vi } from "vitest";
import { errorText } from "../../lib/api";
import { draftWrites, pendingText, settleWithin, whenOnline } from "./Editors";

describe("InlineText saving", () => {
  it("saves what was typed after leaving the field", () => {
    expect(pendingText("Notiz die bleibt", "", "", true)).toBe(
      "Notiz die bleibt",
    );
    expect(pendingText("Angebot  senden ", "Angebot", "Angebot", false)).toBe(
      "Angebot senden",
    );
  });

  it("saves nothing when the text did not change or a title would be empty", () => {
    expect(pendingText("Angebot", "Angebot", "Angebot", false)).toBeNull();
    expect(pendingText(" Angebot ", "Angebot", "Angebot", false)).toBeNull();
    expect(pendingText("   ", "Angebot", "Angebot", false)).toBeNull();
    expect(pendingText("", "Alt", "Alt", true)).toBe("");
  });
});

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/**
 * A title as its writes see it: what is typed, and what the server has.
 * Each save waits until the test answers it, like a slow connection.
 */
function title(start: string) {
  const state = { text: start, saved: start };
  const answers: ((failure?: Error) => void)[] = [];
  const save = vi.fn(
    (text: string) =>
      new Promise<void>((resolve, reject) =>
        answers.push((failure) => {
          if (failure) return reject(failure);
          state.saved = text;
          resolve();
        }),
      ),
  );
  const writes = draftWrites(save, () =>
    pendingText(state.text, state.saved, state.saved, false),
  );
  return { state, save, answers, writes };
}

describe("writes of one field", () => {
  it("does not end the edit when an older save lands while newer text is typed", async () => {
    const field = title("Angebot");
    field.state.text = "Angebot senden";
    const first = field.writes.flush(); // Escape
    await tick();
    expect(field.save).toHaveBeenCalledWith("Angebot senden");
    // Back in the field while that save is out, typing on.
    field.state.text = "Angebot senden bis Freitag";
    field.answers[0]();
    expect(await first).toEqual({ failure: null, saved: false });
  });

  it("writes one at a time and the newest text last", async () => {
    const field = title("Angebot");
    field.state.text = "Angebot senden";
    const first = field.writes.flush();
    await tick();
    field.state.text = "Angebot senden bis Freitag";
    const second = field.writes.flush(); // a second blur while the first is out
    await tick();
    expect(field.save).toHaveBeenCalledTimes(1);
    field.answers[0]();
    expect((await first).saved).toBe(false);
    await tick();
    expect(field.save).toHaveBeenCalledTimes(2);
    expect(field.save).toHaveBeenLastCalledWith("Angebot senden bis Freitag");
    field.answers[1]();
    expect(await second).toEqual({ failure: null, saved: true });
    expect(field.writes.busy()).toBe(false);
  });

  it("hands back why a write failed, and the next flush tries the text again", async () => {
    const field = title("Angebot");
    const tooLong = new Error("Title is too long: 148/120 characters");
    field.state.text = "x".repeat(148);
    const first = field.writes.flush();
    await tick();
    field.answers[0](tooLong);
    expect(await first).toEqual({ failure: tooLong, saved: false });
    field.state.text = "Kurz";
    const again = field.writes.flush();
    await tick();
    expect(field.save).toHaveBeenLastCalledWith("Kurz");
    field.answers[1]();
    expect((await again).saved).toBe(true);
  });

  it("writes nothing when nothing is pending, such as after a discard", async () => {
    const field = title("Angebot");
    expect(await field.writes.flush()).toEqual({ failure: null, saved: true });
    expect(field.save).not.toHaveBeenCalled();
  });
});

describe("leaving over text that is not saved", () => {
  afterEach(() => vi.useRealTimers());

  it("does not wait forever for a save that does not come back", async () => {
    vi.useFakeTimers();
    const answer = settleWithin(new Promise(() => {}), 1500);
    await vi.advanceTimersByTimeAsync(1500);
    expect(await answer).toBe("slow");
    expect(await settleWithin(Promise.resolve("saved"), 1500)).toBe("saved");
  });

  it("fails a save at once while offline instead of holding it for later", async () => {
    const save = vi.fn(async () => {});
    const failure = await whenOnline(false, save).catch((error) => error);
    expect(save).not.toHaveBeenCalled();
    expect(errorText(failure, "en")).toBe("No connection to the server.");
    await whenOnline(true, save);
    expect(save).toHaveBeenCalledOnce();
  });
});

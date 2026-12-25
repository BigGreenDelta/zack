import { afterAll, beforeAll, expect, it } from "vitest";
import * as w from "./world.ts";

/** Every read before and after the hidden project exists, by one caller. */
export function sameAnswers(title: string, who: w.Viewer) {
  beforeAll(() => w.createWorld(who), 300_000);
  afterAll(() => w.database.close());

  it(`answers ${title} every read exactly as if the hidden project did not exist`, async () => {
    const after = await w.everything(who, w.regular);
    const different: string[] = [];
    for (const [call, text] of w.before) {
      const next = after.get(call) ?? "";
      if (next === text) continue;
      let at = 0;
      while (text[at] === next[at]) at++;
      different.push(
        `${call}: was ${text.slice(Math.max(0, at - 80), at + 60)} now ${next.slice(Math.max(0, at - 80), at + 60)}`,
      );
    }
    expect(different).toEqual([]);
  }, 300_000);
}

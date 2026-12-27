import { describe, expect, it } from "vitest";
import { rangeDash, t } from "../src/index.ts";

describe("Russian counts and ranges", () => {
  it("declines what stands behind a number", () => {
    const count = (n: number) => [
      t("ru", "desktopWikiMemory.sourceCount", { count: n }),
      t("ru", "webIdeas.stimmenAnzahl", { count: n }),
      t("ru", "desktopKeys.activeCount", { count: n }),
      t("ru", "webTime.leistungenAnzahl", { count: n }),
      t("ru", "webIdeas.exp", { runningExperiments: n }),
    ];
    expect(count(1)).toEqual([
      "· 1 источник",
      "1 голос",
      "1 разрешение",
      "1 запись",
      "1 тест",
    ]);
    expect(count(3)).toEqual([
      "· 3 источника",
      "3 голоса",
      "3 разрешения",
      "3 записи",
      "3 теста",
    ]);
    expect(count(5)).toEqual([
      "· 5 источников",
      "5 голосов",
      "5 разрешений",
      "5 записей",
      "5 тестов",
    ]);
  });

  it("keeps two buttons apart that German calls the same", () => {
    expect(t("ru", "webWiki.loesen")).toBe("Открепить");
    expect(t("ru", "webWiki.entsperren")).toBe("Снять защиту");
    expect(t("de", "webWiki.loesen")).toBe(t("de", "webWiki.entsperren"));
  });

  it("puts a plain hyphen between two dates only in Russian", () => {
    expect(rangeDash("ru")).toBe("-");
    expect(rangeDash("en")).toBe("\u2013");
    expect(rangeDash("de")).toBe("\u2013");
  });
});

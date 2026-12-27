import { z } from "zod";
import { validation } from "../errors.ts";
import { defineOp } from "../ops/define.ts";
import { datetime } from "../ops/fields.ts";
import { timezone } from "./calendar.ts";
import { parseNaturalDate } from "./parse-date-pure.ts";

export * from "./parse-date-pure.ts";

function resolveTimeZone(tz: string) {
  try {
    new Intl.DateTimeFormat("en-CA", { timeZone: tz }).format(new Date(0));
    return tz;
  } catch {
    validation("Choose a valid IANA time zone, e.g. Europe/Berlin.");
  }
}

export const timeParse = defineOp({
  name: "time.parse",
  kind: "read",
  // A web field helper; agents pass ISO dates.
  mcp: "code-only",
  summary:
    "Parse German or English natural dates, times, ranges and recurrence from text.",
  positional: ["text"],
  input: z.strictObject({
    text: z
      .string()
      .max(400)
      .describe("Free text or date expression in German or English."),
    now: datetime
      .optional()
      .describe("Reference timestamp (ISO 8601). Defaults to server now."),
    tz: z
      .string()
      .min(1)
      .max(80)
      .optional()
      .describe("IANA time zone. Defaults to the workspace timezone."),
    locale: z
      .enum(["de", "en", "ru"])
      .optional()
      .describe("Output label language (default de). Input accepts both."),
  }),
  async handler(ctx, { text, now, tz, locale }) {
    const zone = resolveTimeZone(tz ?? timezone(ctx));
    const reference = now ? new Date(now) : ctx.now;
    return parseNaturalDate(text, {
      now: reference,
      tz: zone,
      locale: locale ?? "de",
    });
  },
});

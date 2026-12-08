/**
 * Reads a plain German time phrase ("2h gestern Angebot", "9 bis 11 Daily",
 * "seit 9:30 Review") into its time parts and the words that remain. Pure: the
 * operation `time.parse` resolves the remaining words to a project and task.
 */
export type TimePhrase = {
  /** Local date the phrase names, or the reference day. */
  day: string;
  /** True when the phrase named a day itself. */
  dayNamed: boolean;
  /** Local wall-clock start "HH:MM". */
  start?: string;
  /** Local wall-clock end "HH:MM". */
  end?: string;
  seconds?: number;
  /** "seit 9" / "ab 9": a start without an end. */
  since: boolean;
  billable?: boolean;
  task?: number;
  project?: string;
  /** What is left once the time words are gone. */
  text: string;
};

const weekdays = [
  "montag",
  "dienstag",
  "mittwoch",
  "donnerstag",
  "freitag",
  "samstag",
  "sonntag",
];
const shortDays = ["mo", "di", "mi", "do", "fr", "sa", "so"];
const numerals: Record<string, number> = {
  ein: 1,
  eine: 1,
  einer: 1,
  einen: 1,
  zwei: 2,
  drei: 3,
  vier: 4,
  fünf: 5,
  fuenf: 5,
  sechs: 6,
  sieben: 7,
  acht: 8,
  neun: 9,
  zehn: 10,
};
const hourWord = String.raw`(?:h|std\.?|stunden?|stunde)`;
const minuteWord = String.raw`(?:m|min\.?|minuten?|minute)`;
const clock = String.raw`(\d{1,2})(?:[:.](\d{2}))?`;
const B = String.raw`(?<![\p{L}\d])`;
const E = String.raw`(?![\p{L}\d])`;

const plus = (day: string, days: number) =>
  new Date(Date.parse(day) + days * 86400000).toISOString().slice(0, 10);
const isoWeekday = (day: string) => new Date(day).getUTCDay() || 7;
const hm = (hours: number, minutes = 0) =>
  hours > 24 || minutes > 59 || (hours === 24 && minutes > 0)
    ? undefined
    : `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;

function cut(state: { text: string }, pattern: RegExp) {
  const match = pattern.exec(state.text);
  if (match)
    state.text = `${state.text.slice(0, match.index)} ${state.text.slice(match.index + match[0].length)}`;
  return match;
}

export function parseTimePhrase(input: string, today: string): TimePhrase {
  const state = { text: ` ${input.replace(/\s+/g, " ").trim()} ` };
  const result: TimePhrase = {
    day: today,
    dayNamed: false,
    since: false,
    text: "",
  };

  const task = cut(state, new RegExp(`${B}z-?(\\d{1,7})${E}`, "iu"));
  if (task) result.task = Number(task[1]);
  const project = cut(state, /(?:^|\s)#([a-z0-9][a-z0-9-]*)/i);
  if (project) result.project = project[1].toLowerCase();

  if (cut(state, new RegExp(`${B}nicht abrechenbar${E}`, "iu")))
    result.billable = false;
  else if (cut(state, new RegExp(`${B}abrechenbar${E}`, "iu")))
    result.billable = true;

  // Dates: 3.12., 03.12.2026, 2026-12-03.
  const isoDate = cut(state, /(?:^|\s)(\d{4})-(\d{2})-(\d{2})(?=\s)/);
  const dotted = isoDate
    ? null
    : cut(
        state,
        new RegExp(
          `${B}(?:am\\s+)?(\\d{1,2})\\.(\\d{1,2})\\.(\\d{2,4})?(?=\\s)`,
          "iu",
        ),
      );
  if (isoDate) {
    result.day = `${isoDate[1]}-${isoDate[2]}-${isoDate[3]}`;
    result.dayNamed = true;
  } else if (dotted) {
    const year = dotted[3]
      ? Number(dotted[3].length === 2 ? `20${dotted[3]}` : dotted[3])
      : Number(today.slice(0, 4));
    let day = `${year}-${dotted[2].padStart(2, "0")}-${dotted[1].padStart(2, "0")}`;
    // "3.1." in December means the coming January only if a year is given.
    if (!dotted[3] && day > today) day = `${year - 1}${day.slice(4)}`;
    if (Number.isFinite(Date.parse(day))) {
      result.day = day;
      result.dayNamed = true;
    }
  } else {
    const relative = cut(
      state,
      new RegExp(`${B}(vorgestern|gestern|heute|morgen)${E}`, "iu"),
    );
    if (relative) {
      const offsets: Record<string, number> = {
        vorgestern: -2,
        gestern: -1,
        heute: 0,
        morgen: 1,
      };
      result.day = plus(today, offsets[relative[1].toLowerCase()]);
      result.dayNamed = true;
    } else {
      const named = cut(
        state,
        new RegExp(
          `${B}(?:(letzten|letzte|vergangenen)\\s+|am\\s+)?(${weekdays.join("|")}|(?:${shortDays.join("|")})\\.)${E}`,
          "iu",
        ),
      );
      const short = named
        ? null
        : cut(
            state,
            new RegExp(
              `${B}(?:letzten|am)\\s+(${shortDays.join("|")})${E}`,
              "iu",
            ),
          );
      const word = (named?.[2] ?? short?.[1])?.toLowerCase().replace(".", "");
      if (word) {
        const index =
          (weekdays.indexOf(word) + 1 || shortDays.indexOf(word) + 1) - 0;
        let back = (isoWeekday(today) - index + 7) % 7;
        if (back === 0 && named?.[1]) back = 7;
        result.day = plus(today, -back);
        result.dayNamed = true;
      }
    }
  }

  // Intervals: "9 bis 11", "von 9:30 bis 11 Uhr", "14-16", "9.15–10.45".
  const interval = cut(
    state,
    new RegExp(
      `${B}(?:von\\s+)?${clock}(?:\\s*uhr)?\\s*(?:bis|-|–)\\s*${clock}(?:\\s*uhr)?${E}`,
      "iu",
    ),
  );
  if (interval) {
    const start = hm(Number(interval[1]), Number(interval[2] ?? 0));
    const end = hm(Number(interval[3]), Number(interval[4] ?? 0));
    if (start && end) {
      result.start = start;
      result.end = end;
    }
  } else {
    const since = cut(
      state,
      new RegExp(`${B}(seit|ab|um)\\s+${clock}(?:\\s*uhr)?${E}`, "iu"),
    );
    const start = since && hm(Number(since[2]), Number(since[3] ?? 0));
    if (since && start) {
      result.start = start;
      result.since = since[1].toLowerCase() !== "um";
    }
  }

  // Durations: 2h, 1,5 Std, 90 min, 1h30, 1:30, eine halbe Stunde.
  const words: [RegExp, (m: RegExpExecArray) => number][] = [
    [
      new RegExp(
        `${B}(\\d+)\\s*${hourWord}\\s*(\\d+)\\s*(?:${minuteWord})?${E}`,
        "iu",
      ),
      (m) => Number(m[1]) * 3600 + Number(m[2]) * 60,
    ],
    [
      new RegExp(`${B}(\\d+(?:[.,]\\d+)?)\\s*${hourWord}${E}`, "iu"),
      (m) => Math.round(Number(m[1].replace(",", ".")) * 3600),
    ],
    [
      new RegExp(`${B}(\\d+)\\s*${minuteWord}${E}`, "iu"),
      (m) => Number(m[1]) * 60,
    ],
    [
      new RegExp(`${B}(\\d{1,2}):([0-5]\\d)(?:\\s*${hourWord})?${E}`, "iu"),
      (m) => Number(m[1]) * 3600 + Number(m[2]) * 60,
    ],
    [
      new RegExp(
        `${B}(?:(?:eine|einer)\\s+)?(dreiviertel|drei\\s+viertel|halbe|viertel)\\s*stunde${E}`,
        "iu",
      ),
      (m) =>
        m[1].toLowerCase().startsWith("drei")
          ? 2700
          : m[1].toLowerCase() === "halbe"
            ? 1800
            : 900,
    ],
    [
      new RegExp(`${B}(anderthalb|eineinhalb)\\s+stunden${E}`, "iu"),
      () => 5400,
    ],
    [
      new RegExp(
        `${B}(${Object.keys(numerals).join("|")})\\s+(?:${hourWord})${E}`,
        "iu",
      ),
      (m) => numerals[m[1].toLowerCase()] * 3600,
    ],
  ];
  for (const [pattern, seconds] of words) {
    const match = cut(state, pattern);
    if (match) {
      result.seconds = seconds(match);
      break;
    }
  }

  result.text = state.text
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^(?:(?:für|fuer|an|am|auf|bei|im|zu|mit)\s+)+/iu, "")
    .replace(/\s+(?:für|fuer|an|am|auf|bei|im|zu|mit)$/iu, "")
    .replace(/^[,;:–-]\s*|\s*[,;:–-]$/g, "")
    .trim();
  return result;
}

/** Lower-case and fold umlauts so "Lösung" matches "loesung" and "losung". */
export function fold(text: string) {
  return text
    .toLowerCase()
    .replace(/ä/g, "a")
    .replace(/ö/g, "o")
    .replace(/ü/g, "u")
    .replace(/ß/g, "ss")
    .replace(/ae/g, "a")
    .replace(/oe/g, "o")
    .replace(/ue/g, "u")
    .normalize("NFKD")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
}
export const tokens = (text: string) =>
  fold(text)
    .split(" ")
    .filter((word) => word.length > 1);

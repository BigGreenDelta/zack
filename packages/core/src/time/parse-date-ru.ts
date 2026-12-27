import type { DateLocale, LocaleVocabulary } from "./parse-date-pure.ts";

/** How a day is named to a Russian reader; reading is done below. */
const accusative: Record<string, string> = {
  Понедельник: "Каждый понедельник",
  Вторник: "Каждый вторник",
  Среда: "Каждую среду",
  Четверг: "Каждый четверг",
  Пятница: "Каждую пятницу",
  Суббота: "Каждую субботу",
  Воскресенье: "Каждое воскресенье",
};
const plural = new Intl.PluralRules("ru");
const count = (n: number, one: string, few: string, many: string) => {
  const form = plural.select(n);
  return `${n} ${form === "one" ? one : form === "few" ? few : many}`;
};

export const russianDateLabels: LocaleVocabulary = {
  shortWeekdays: ["", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"],
  fullWeekdays: [
    "",
    "Понедельник",
    "Вторник",
    "Среда",
    "Четверг",
    "Пятница",
    "Суббота",
    "Воскресенье",
  ],
  shortMonths: [
    "",
    "янв.",
    "февр.",
    "марта",
    "апр.",
    "мая",
    "июня",
    "июля",
    "авг.",
    "сент.",
    "окт.",
    "нояб.",
    "дек.",
  ],
  fullMonths: [
    "",
    "Январь",
    "Февраль",
    "Март",
    "Апрель",
    "Май",
    "Июнь",
    "Июль",
    "Август",
    "Сентябрь",
    "Октябрь",
    "Ноябрь",
    "Декабрь",
  ],
  weekdays: {},
  months: {},
  numbers: {},
  relativeDays: {},
  dayParts: [],
  labels: {
    today: "Сегодня",
    tomorrow: "Завтра",
    dayAfterTomorrow: "Послезавтра",
    yesterday: "Вчера",
    dayBeforeYesterday: "Позавчера",
    thisWeek: "Эта неделя",
    lastWeek: "Прошлая неделя",
    nextWeek: "Следующая неделя",
    thisMonth: "Этот месяц",
    lastMonth: "Прошлый месяц",
    nextMonth: "Следующий месяц",
    everyDay: "Каждый день",
    weekdays: "По будням",
    every: (name) => accusative[name] ?? name,
    everyNWeeks: (n, days) =>
      `Раз в ${count(n, "неделю", "недели", "недель")} (${days})`,
    everyWeek: (days) => `Каждую неделю (${days})`,
    lastNDays: (n) => `За ${count(n, "день", "дня", "дней")}`,
    lastNWeeks: (n) => `За ${count(n, "неделю", "недели", "недель")}`,
    since: (label) => `${label} и позже`,
  },
};

// Reading: each Russian phrase becomes the English one that the parser knows.

const weekdays: [pattern: string, english: string][] = [
  ["понедельник(?:а|у|ам)?", "monday"],
  ["вторник(?:а|у|ам)?", "tuesday"],
  ["сред(?:а|ы|е|у|ам)", "wednesday"],
  ["четверг(?:а|у|ам)?", "thursday"],
  ["пятниц(?:а|ы|е|у|ам)", "friday"],
  ["суббот(?:а|ы|е|у|ам)", "saturday"],
  ["воскресень(?:е|я|ю|ям)", "sunday"],
  ["пн\\.?", "monday"],
  ["вт\\.?", "tuesday"],
  ["ср\\.?", "wednesday"],
  ["чт\\.?", "thursday"],
  ["пт\\.?", "friday"],
  ["сб\\.?", "saturday"],
  ["вс\\.?", "sunday"],
];
const months: [pattern: string, english: string][] = [
  ["январ[ьяе]|янв\\.?", "jan"],
  ["феврал[ьяе]|февр?\\.?", "feb"],
  ["март[ае]?|мар\\.?", "mar"],
  ["апрел[ьяе]|апр\\.?", "apr"],
  ["ма[йяе]", "may"],
  ["июн[ьяе]|июн\\.?", "jun"],
  ["июл[ьяе]|июл\\.?", "jul"],
  ["август[ае]?|авг\\.?", "aug"],
  ["сентябр[ьяе]|сент?\\.?", "sep"],
  ["октябр[ьяе]|окт\\.?", "oct"],
  ["ноябр[ьяе]|нояб?\\.?", "nov"],
  ["декабр[ьяе]|дек\\.?", "dec"],
];
const numbers: Record<string, number> = {
  один: 1,
  одну: 1,
  два: 2,
  две: 2,
  пару: 2,
  три: 3,
  четыре: 4,
  пять: 5,
  шесть: 6,
  семь: 7,
  восемь: 8,
  девять: 9,
  десять: 10,
};
const any = (table: [string, string][]) =>
  `(?:${table.map(([pattern]) => pattern).join("|")})`;
const find = (table: [string, string][], word: string) =>
  table.find(([pattern]) =>
    new RegExp(`^(?:${pattern})$`, "iu").test(word),
  )?.[1];

const day = any(weekdays);
const month = any(months);
const n = `(\\d+|${Object.keys(numbers).join("|")})`;
const num = (word = "1") => numbers[word.toLowerCase()] ?? Number(word);
const unit = (word: string) =>
  /^д/iu.test(word) ? "days" : /^н/iu.test(word) ? "weeks" : "months";
const units = "(дн(?:я|ей)|день|недел(?:ю|и|ь)|месяц(?:а|ев)?)";
/** "до пятницы", "к пятнице" are a deadline; "в", "на" only name the day. */
const before = "(?:(?:в|во|на|к|ко|до)\\s+)?";
const hour = (h: number, part = "") => {
  if (/^(?:дня|вечера)$/iu.test(part) && h < 12) return h + 12;
  return /^ночи$/iu.test(part) && h === 12 ? 0 : h;
};
const time = (h: number, m = "00") =>
  h < 24 ? `${String(h).padStart(2, "0")}:${m}` : undefined;

/** The end of "14.01", "14.01.2027", "14/01", "2027-01-14". */
const figures =
  "(?:\\d{1,2}(?:\\.\\d{1,2}|[/-](?:0[1-9]|1[0-2]))(?:[./-](?:\\d{4}|\\d{2})?)?|\\d{4}-\\d{2}-\\d{2})";

type Rule = [
  pattern: string,
  english: (groups: string[], besideDay: () => boolean) => string | undefined,
];
const rules: Rule[] = [
  // Recurrence
  [
    `кажд(?:ые|ую)\\s+${n}\\s+недел[иью](?:\\s+(?:в|во|по)\\s+(${day}))?`,
    ([count, name]) =>
      `every ${num(count)} weeks${name ? ` on ${find(weekdays, name)}` : ""}`,
  ],
  [`кажд(?:ый|ую|ое)\\s+(${day})`, ([name]) => `every ${find(weekdays, name)}`],
  [
    "по\\s+((?:понедельник|вторник|сред|четверг|пятниц|суббот)ам|воскресеньям)",
    ([name]) => `every ${find(weekdays, name)}`,
  ],
  ["каждый\\s+день|ежедневно", () => "every day"],
  ["по\\s+будням|каждый\\s+будний\\s+день", () => "every weekday"],
  ["каждую\\s+неделю|еженедельно", () => "every week"],
  // Weeks and months
  [
    `(?:на\\s+)?следующ(?:ей|ая)\\s+недел[ея]\\s+(?:в|во)\\s+(${day})`,
    ([name]) => `next week ${find(weekdays, name)}`,
  ],
  ["(?:на\\s+)?следующ(?:ей|ая|ую)\\s+недел(?:е|я|ю)", () => "next week"],
  ["(?:в\\s+)?следующ(?:ем|ий)\\s+месяц[е]?", () => "next month"],
  [
    "(?:на\\s+)?(?:прошл|последн)(?:ой|ая|ую)\\s+недел(?:е|я|ю)",
    () => "last week",
  ],
  ["(?:в\\s+)?прошл(?:ом|ый)\\s+месяц[е]?", () => "last month"],
  ["(?:на\\s+)?эт(?:ой|а|у)\\s+недел(?:е|я|ю)", () => "this week"],
  ["(?:в\\s+)?эт(?:ом|от)\\s+месяц[е]?", () => "this month"],
  [
    "(?:за\\s+)?последни[ей]\\s+(\\d+)\\s+(дн(?:я|ей)|день|недел(?:ю|и|ь))",
    ([count, word]) => `last ${count} ${unit(word)}`,
  ],
  [
    `(?:${n}\\s+)?(дн(?:я|ей)|день|недел(?:ю|и|ь))\\s+назад`,
    ([count, word]) =>
      `vor ${num(count)} ${unit(word) === "days" ? "tagen" : "wochen"}`,
  ],
  [
    `через\\s+(?:${n}\\s+)?${units}`,
    ([count, word]) => `in ${num(count)} ${unit(word)}`,
  ],
  ["(?:до|к|в)\\s+конц(?:а|у|е)\\s+недели", () => "end of week"],
  ["(?:до|к|в)\\s+конц(?:а|у|е)\\s+месяца", () => "end of month"],
  ["(?:на|в|к|до)\\s+выходн(?:ые|ых|ым)", () => "weekend"],
  // Days
  [
    `${before}(\\d{1,2})(?:-?(?:го|е))?\\s+(${month})(?:\\s+(20\\d{2})(?:\\s*(?:года|г\\.?))?)?`,
    ([date, name, year]) =>
      `by ${date} ${find(months, name)}${year ? ` ${year}` : ""}`,
  ],
  [
    "(?:в|на|к|до)\\s+(\\d{1,2}\\.\\d{1,2}\\.(?:20\\d{2}|\\d{2})?)",
    ([date]) => `bis ${date}`,
  ],
  [
    `${before}(послезавтра|завтра|сегодня|позавчера|вчера)(?:\\s+(утром|дн[её]м|вечером|ночью))?`,
    ([word]) =>
      ({
        послезавтра: "übermorgen",
        завтра: "tomorrow",
        сегодня: "today",
        позавчера: "vorgestern",
        вчера: "yesterday",
      })[word.toLowerCase()],
  ],
  [
    `(?:(?:в|во|на)\\s+)?(?:следующ|ближайш|эт)(?:ий|ую|ее|от|у|о)\\s+(${day})`,
    ([name]) => `next ${find(weekdays, name)}`,
  ],
  [`(?:в|во|на|к|ко|до)\\s+(${day})`, ([name]) => `on ${find(weekdays, name)}`],
  // Alone, "среда" is also an environment: it counts only as the whole text.
  // After a number "вт" is watts and "пт" points; after a time it is a day.
  // Right after a date in figures ("14.01 чт") it only repeats that date.
  [
    `(?<!${figures}[\\s,(]+)(понедельник|вторник|четверг|пятниц[ау]|суббот[ау]|воскресенье|(?:пн|чт|сб|вс|(?<!(?<![\\d:])\\d+\\s*)(?:вт|пт))\\.?)`,
    ([name]) => find(weekdays, name),
  ],
  // Times. "3 дня" and "2 ночи" alone are lengths, and so is "на 3 дня".
  // "в 3 дня" is "within three days" too: a time only beside a day.
  [
    "(в|к|на)\\s+([01]?\\d|2[0-3])(?::([0-5]\\d))?\\s*(час(?:а|ов)?\\s+)?(утра|дня|вечера|ночи)",
    ([word, h, m, hours, part], besideDay) => {
      const length = !m && !hours && /^2?[234]$/.test(h);
      if (length && /^на$/iu.test(word) && /^(?:дня|ночи)$/iu.test(part))
        return undefined;
      if (length && /^в$/iu.test(word) && /^дня$/iu.test(part) && !besideDay())
        return undefined;
      return time(hour(Number(h), part), m);
    },
  ],
  [
    "([01]?\\d|2[0-3])(?::([0-5]\\d))?\\s*(?:час(?:а|ов)?\\s+)?(утра|вечера)",
    ([h, m, part]) => time(hour(Number(h), part), m),
  ],
  [
    "(?:в|к|на)\\s+([01]?\\d|2[0-3]):([0-5]\\d)",
    ([h, m]) => time(Number(h), m),
  ],
  ["(?:в|к)\\s+([01]?\\d|2[0-3])\\s*час(?:а|ов)?", ([h]) => time(Number(h))],
  ["в\\s+полдень", () => "12:00"],
];
const compile = (pattern: string) =>
  new RegExp(`(?<![\\p{L}\\d@#/!.:-])(?:${pattern})(?![\\p{L}\\d:-])`, "giu");
const compiled = rules.map(
  ([pattern, english]) => [compile(pattern), english] as const,
);
const wholeDay = /^\s*(сред[ау]|ср\.?)(?=\s|$)/iu;
const wholeMonth = new RegExp(
  `^\\s*(?:в\\s+)?(${month})(?:\\s+(20\\d{2}))?\\s*$`,
  "iu",
);
/**
 * "31.12" without the last dot, which only a Russian reader means as a day.
 * Only as the whole text, with a time at most: in a sentence it is just as
 * often a version or a price ("до 18.02").
 */
const shortDate =
  /^\s*((?:(?:в|на|к|до)\s+)?([0-3]?\d)\.(0[1-9]|1[0-2]))(?:\s+(?:(?:в|к)\s+)?\d{1,2}:\d{2})?\s*$/iu;

/** Days the parser reads by itself: "28.12.", "tomorrow", "Montag". */
const otherDay =
  "\\d{1,2}\\.\\d{1,2}\\.(?:\\d{4}|\\d{2})?|today|tomorrow|heute|(?:über)?morgen|(?:mon|tues|wednes|thurs|fri|satur|sun)day|(?:mon|diens|donners|frei|sams|sonn)tag|mittwoch";
/** "28.12" right beside a time; "версия 2.10" and "цену до 9.05" are none. */
const bareDate =
  "(?<!(?:верс(?:и\\p{L}*)?[\\s.:№]+|(?:(?:релиз|сборк|цен)\\p{L}*|version|release|ubuntu|debian|android|ios|macos|node(?:\\.js)?|python|php|postgres(?:ql)?)\\s+)(?:(?:в|на|к|до)\\s+)?)(?:(?:в|на|к|до)\\s+)?([0-3]?\\d)\\.(0[1-9]|1[0-2])";
const beside = (pattern: string) =>
  [
    new RegExp(`(?<![\\p{L}\\d.])(?:${pattern})(?=[\\s,]*$)`, "iu"),
    new RegExp(`(?<=^[\\s,]*)(?:${pattern})(?![\\p{L}\\d.])`, "iu"),
  ] as const;
const besideOther = beside(otherDay);
const besideBare = beside(bareDate);
const clock = /(?<![\d.:])(?:[01]?\d|2[0-3]):[0-5]\d(?![\d:])/gu;
// A leap year, so that 29.02 is a day.
const isDay = (d: string, m: string) =>
  new Date(Date.UTC(2028, Number(m) - 1, Number(d))).getUTCDate() === Number(d);

export type RussianDate = {
  text: string;
  /** A stretch of the English text as a stretch of the typed one. */
  span: (start: number, end: number) => { start: number; end: number };
};

/** The text with its Russian day words in English; undefined without any. */
export function readRussianDate(
  text: string,
  locale: DateLocale,
): RussianDate | undefined {
  type Piece = { start: number; end: number; english: string };
  const pieces: Piece[] = [];
  const add = (start: number, end: number, english?: string) => {
    if (english && !pieces.some((p) => start < p.end && end > p.start))
      pieces.push({ start, end, english });
  };
  /**
   * Whether a day, not a whole week or month, stands right beside. A date
   * without its last dot becomes a day only here.
   */
  const besideDay = (start: number, end: number) => {
    const sides = [text.slice(0, start), text.slice(end)];
    if (
      sides.some((side, i) => besideOther[i].test(side)) ||
      pieces.some(
        (p) =>
          !/(?:next|last|this|of) (?:week|month)$|^\d\d:\d\d$/.test(
            p.english,
          ) &&
          /^[\s,]*$/u.test(
            p.end <= start
              ? text.slice(p.end, start)
              : text.slice(end, p.start),
          ),
      )
    )
      return true;
    if (locale !== "ru") return false;
    for (const [i, side] of sides.entries()) {
      const bare = besideBare[i].exec(side);
      if (!bare || !isDay(bare[1], bare[2])) continue;
      const from = bare.index + (i ? end : 0);
      add(from, from + bare[0].length, `bis ${bare[1]}.${bare[2]}.`);
      return true;
    }
    return false;
  };
  if (/[а-яё]/iu.test(text)) {
    const only = wholeMonth.exec(text);
    if (only)
      add(
        text.search(/\S/u),
        text.trimEnd().length,
        `${find(months, only[1])}${only[2] ? ` ${only[2]}` : ""}`,
      );
    const first = wholeDay.exec(text);
    if (first) add(first[0].search(/\S/u), first[0].length, "wednesday");
    for (const [pattern, english] of compiled)
      for (const match of text.matchAll(pattern)) {
        const start = match.index;
        const end = start + match[0].length;
        add(
          start,
          end,
          english(match.slice(1), () => besideDay(start, end)),
        );
      }
    // A date without its last dot beside any other time: "28.12 в 15:00".
    for (const p of pieces.filter((p) => /^\d\d:\d\d$/.test(p.english)))
      besideDay(p.start, p.end);
    for (const { index, 0: typed } of text.matchAll(clock))
      if (!pieces.some((p) => index >= p.start && index < p.end))
        besideDay(index, index + typed.length);
  }
  const short = locale === "ru" ? shortDate.exec(text) : null;
  if (short) {
    const start = text.search(/\S/u);
    add(start, start + short[1].length, `bis ${short[2]}.${short[3]}.`);
  }
  if (!pieces.length) return undefined;
  pieces.sort((a, b) => a.start - b.start);

  let result = "";
  let at = 0;
  const placed = pieces.map((piece) => {
    result += text.slice(at, piece.start);
    const from = result.length;
    result += piece.english;
    at = piece.end;
    return { ...piece, from, to: result.length };
  });
  result += text.slice(at);
  const back = (index: number, edge: "start" | "end") => {
    let shift = 0;
    for (const piece of placed) {
      if (index >= piece.from && index <= piece.to) {
        if (index === piece.from && edge === "end") break;
        if (index === piece.to && edge === "start") {
          shift = piece.end - piece.to;
          continue;
        }
        return piece[edge];
      }
      if (index > piece.to) shift = piece.end - piece.to;
    }
    return index + shift;
  };
  return {
    text: result,
    span: (start, end) => ({
      start: back(start, "start"),
      end: back(end, "end"),
    }),
  };
}

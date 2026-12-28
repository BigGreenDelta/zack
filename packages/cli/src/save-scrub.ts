const mark = "[secret removed]";

// Run these before looking for labels. A key can span many lines or be cut off.
const shapes = [
  /-----BEGIN [^-\n]{0,40}PRIVATE KEY(?: BLOCK)?-----(?:[\s\S]{0,20000}?-----END [^-\n]{0,40}PRIVATE KEY(?: BLOCK)?-----|(?:\s|\\n|[A-Za-z0-9+/=:,-])*)/g,
  /AGE-SECRET-KEY-1[0-9A-Z]{20,}/g,
  /\beyJ[\w-]{8,}\.[\w-]{8,}(?:\.[\w-]*){0,3}/g,
  /\b(?:sk|rk|pk)[-_](?:ant|proj|live|test|or|svcacct|admin|lf)[-_][\w-]{12,}|\bsk-[\w-]{20,}/g,
  /\b(?:gh[pousr]_|github_pat_|glpat-|gldt-|zk_|npm_|pypi-|hf_|gsk_|figd_|dop_v1_|shp(?:at|ss|ca)_|tskey-|xai-|r8_|lin_api_|ntn_|secret_|sntrys_|dckr_pat_|cfut_|cfat_|ops_|whsec_|perm-|GOCSPX-|AIza|ya29\.|1\/\/0)[\w.=-]{16,}/g,
  /\b(?:xox[a-z]|xapp)-[\w-]{10,}|\b[MNO][\w-]{23,27}\.[\w-]{6}\.[\w-]{27,}/g,
  /\b(?:key-|SK)[0-9a-f]{32}\b|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b|\bSG\.[\w-]{16,}\.[\w-]{16,}/g,
  /\b\d{8,10}:[\w-]{35}(?![\w-])|\bA3-[A-Z0-9]{6}-[A-Z0-9]{5,6}(?:-[A-Z0-9]{5}){2,5}\b/g,
];

const password = `(?:(?<!1)password|passwd|passphrase|passcode|passwort|pwd|access[_ -]?code|парол[а-я]*)`;
const short = "(?<![a-z])(?:pass|pw)";
const key = String.raw`(?:secret(?!s\b)|token(?!s)|credential|(?:api|access|private|signing|encryption|account|auth|session)[_ -]?key|токен(?!ы|ов|ам|ах)|ключ(?!и|ей|ев|ам|ах)|секрет(?!ы|ов|н))`;
const quotes = "[\"'`*_\\\\]*";
const sign = String.raw`(?:=>|->|\u2192|[:=|]|(?<=\s)[-\u2013\u2014](?=\s))`;
const separator =
  String.raw`[^\S\n]*` +
  sign +
  String.raw`[^\S\n]*` +
  quotes +
  String.raw`[^\S\n]*(?:\n[^\S\n]*)?` +
  quotes;
const words = String.raw`[^\n:=|\[]{0,40}?`;
const value =
  "(?!\\[|<|\\{|/|\\||~|\\$[\\w{(]|op://|\\*{3}|\\.{3}|(?:null|none|nil|true|false|undefined|string|str|bool|required|optional|1password)\\b)";
const word = "[^\\s\"'`,;|]";
const plain = "[^\\s\"'`,;]";
const mixed = `(?=${plain}*\\d)(?=${plain}*[a-z])`;

// Punctuation can be part of a password. Take the whole value before
// the single-word rules can split it. Leave nested JSON objects for their
// own fields. A quote followed by punctuation inside a word may be literal.
const passwordValue = new RegExp(
  `((?:${password}${words}|${short}${quotes}[^\\S\\n]*)${sign}(?:[*_]+(?=\\s))?\\s*)(?!\\{\\s*["'][^"'\\n]{1,100}["']\\s*:)` +
    "(\\[secret removed\\]|([\\x60'\"])(?:\\\\[^\\n]|(?!\\3)[^\\n\\\\]){1,300}\\3(?=[\\s,;.)\\]}]|$)(?:[,;.)\\]}](?![\"']|\\w+=)\\S+)?|([\\x60'\"])(?:\\\\[^\\n]|(?!\\4)[^\\n\\\\]){1,300}\\4\\S*|\\S+)",
  "gi",
);
const shortLabel = new RegExp(`^${short}${quotes}[^\\S\\n]*${sign}`, "i");
const sentence = new RegExp(
  `(${password}\\s+(?:is|was|это)\\s+)(["'\x60*]*)((?!\\*)${value}${plain}{4,})`,
  "gi",
);
const placeholder = /^(?:\$(?:[A-Z_][A-Z_0-9]*|\{\w+\})|<[\w-]+>|op:\/\/\S+)$/;

// Keep group one (the label), redact the rest.
const structured = [
  /((?:hooks\.slack\.com\/(?:services|workflows|triggers)\/|discord(?:app)?\.com\/api\/webhooks\/))[\w/-]{12,}/gi,
  /(\bauthorization["'`*_\\]*\s*[:=]\s*["'`*_\\]*(?:(?:bearer|basic|token|digest)\s+)?)(?!\[|op:\/\/|\$)[^\s"'`,;]{8,}/gi,
  /(\b(?:bearer|basic)\s+)(?=[a-z._~+/=-]*\d)[a-z0-9._~+/=-]{12,}/gi,
  /(\bcookie["'`*_\\]*\s*:[ \t]*)[^\s=;]+=[^\n"'`]{6,}/gi,
  /(:\/\/[^\s/:@"'`]{0,200}:)[^\s/@"'`[]{1,200}(?=@)/g,
  /([?&#](?:x-(?:amz|goog)-(?:signature|credential|security-token)|signature|sig|hmac|token|[a-z]{1,12}_token|auth|authkey|key|api_?key|secret|client_secret|password|pwd|pass|code|ticket|session|sid|jwt|st|resourcekey|policy)=)[^&\s"'`<>)[\]]{6,}/gi,
  /(\/(?:reset|verify|confirm|invite|magic)[\w-]*\/)(?=[\w-]*\d)[\w-]{16,}/gi,
  /((?:\s-u|--user)[ =]?["']?(?!\d+:\d+\b)[^\s:"'/]+:)(?!\/\/|\[)[^\s"']{3,}/g,
  /(\b(?:sshpass|mysql\w*|mariadb[\w-]*|7z)\b[^\n|;]*?\s-p\s?["']?)(?!\[|\$|op:\/\/)[^\s"'-][^\s"']{2,}/g,
  new RegExp(
    `(--?(?:${password}|${short}|${key})[\\w-]{0,20}\\s+${quotes})${value}(?:${mixed}|(?=\\S{12}))[^\\s"'\`]{6,}`,
    "gi",
  ),
  new RegExp(
    "((?:passphrase|seed phrase|recovery (?:codes?|phrase))" +
      quotes +
      separator +
      ")" +
      value +
      '[^\\s"\'`*_\\\\][^\\n"`]{3,300}',
    "gi",
  ),
];

const labelled = [
  new RegExp(
    `((?:${password}|${short}|${key})[\\w-]{0,40}["'*\`]*\\s*[:=]\\s*(["'\`]))${value}[^\\s"'\`][^\\n"'\`]{3,200}(?=\\2)`,
    "gi",
  ),
  new RegExp(
    "(" +
      password +
      "[^\\n]{0,40}?[\\s\"'`*(])" +
      value +
      mixed +
      word +
      "{6,}",
    "gi",
  ),
  new RegExp(
    `((?:${key}|\\bkey)${words}${separator})${value}(?:${mixed}(?=${word}{8})|(?=[\\w+/=.~-]{20}))${word}+`,
    "gi",
  ),
  new RegExp(
    `((?:secret(?!s\\b)|секрет(?!ы|ов|н))${quotes}${separator})${value}${word}{4,}`,
    "gi",
  ),
  new RegExp(
    `(\\b[A-Z0-9_]*(?:SECRET|TOKEN|KEY|PASS|PW|CREDENTIAL)[A-Z0-9_]*=["']?)${value}${word}{4,}`,
    "g",
  ),
  new RegExp(
    "(" +
      password +
      "[^\\n`]{0,60}`)" +
      value +
      "(?=[^\\s`]*\\d)[^\\s`]{4,}(?=`)",
    "gi",
  ),
  new RegExp(
    `(${key}[\\w-]{0,40}${quotes}[^\\S\\n]*(?:=>|[:=]|\\bis\\b)[^\\S\\n]*${quotes})${value}(?:${mixed}(?=${plain}{8})|(?=[\\w+/=.~-]{20}))${plain}+`,
    "gi",
  ),
];

function randomLooking(word: string) {
  if (
    (word.match(/\d/g)?.length ?? 0) < 3 ||
    (word.match(/[A-Z]/g)?.length ?? 0) < 4 ||
    (word.match(/[a-z]/g)?.length ?? 0) < 4
  )
    return false;
  if (
    !word
      .split(/[-_]/)
      .some(
        (part) =>
          part.length >= 14 &&
          /\d/.test(part) &&
          /[A-Z]/.test(part) &&
          /[a-z]/.test(part),
      )
  )
    return false;
  const counts = new Map<string, number>();
  for (const c of word) counts.set(c, (counts.get(c) ?? 0) + 1);
  let entropy = 0;
  for (const n of counts.values()) {
    const p = n / word.length;
    entropy -= p * Math.log2(p);
  }
  return entropy >= 4.2;
}

export function redactor() {
  const known = Object.entries(process.env)
    .flatMap(([name, v]) =>
      /token|secret|passw|api_?key|credential|private/i.test(name) &&
      v &&
      v.length >= 12 &&
      !/^(?:\/|op:\/\/)/.test(v)
        ? [v]
        : [],
    )
    .sort((a, b) => b.length - a.length);
  let count = 0;
  const hide = () => {
    count++;
    return mark;
  };
  return {
    get removed() {
      return count;
    },
    clean(raw: string) {
      let text = Buffer.from(raw, "utf8")
        .toString("utf8")
        // biome-ignore lint/suspicious/noControlCharactersInRegex: strip control bytes before storage
        .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g, "");
      for (const shape of shapes) text = text.replace(shape, hide);
      for (const secret of known) text = text.replaceAll(secret, hide);
      for (const pattern of structured)
        text = text.replace(pattern, (_, label) => label + hide());
      text = text.replace(sentence, (match, label, quote, token) =>
        quote || /\d|[a-z][A-Z]|[!@#$%^&+=]/.test(token)
          ? label + quote + hide()
          : match,
      );
      text = text.replace(passwordValue, (match, label, token) => {
        if (
          token === mark ||
          (token.length < 4 && shortLabel.test(label)) ||
          placeholder.test(token) ||
          (/^PWD=$/.test(label) && token.startsWith("/"))
        )
          return match;
        return label + hide();
      });
      for (const pattern of labelled)
        text = text.replace(pattern, (_, label) => label + hide());
      return text.replace(
        /(?<![\w+=-])[a-zA-Z0-9_+=-]{32,}(?![\w+=-])/g,
        (word, index) => {
          const before = text.slice(Math.max(0, index - 300), index);
          if (
            before.endsWith("SHA256:") ||
            (before.endsWith("/") &&
              /(?:^|[\s"'`(<@])(?:https?:\/\/|~?\/)\S*$/.test(before))
          )
            return word;
          return randomLooking(word) ? hide() : word;
        },
      );
    },
  };
}

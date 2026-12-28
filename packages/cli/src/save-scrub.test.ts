import { expect, it, vi } from "vitest";
import { redactor } from "./save-scrub.ts";

// Synthetic examples only.
const sample = "aB3dE5fG7hJ9kL1mN2pQ4rS6tU8vW0xY1zA2bC3d";
const block = [
  "-----BEGIN OPENSSH PRIVATE KEY-----",
  "madeUpBody",
  "-----END OPENSSH PRIVATE KEY-----",
].join("\n");
const hex = "0123456789abcdef".repeat(2);
const secrets = [
  ...[
    `The deploy key (no password):\n${block}`,
    `Pass this key: ${block}`,
    `SSH_PASS=${block}`,
    JSON.stringify({ password: block }),
  ].map((text) => [text, "madeUpBody"]),
  ["Pass it like this: sshpass -p Blue42Sky ssh nas", "Blue42Sky"],
  ["Pass it as: mysql -u root -pBlue42Sky db", "Blue42Sky"],
  ["Pass this header: Cookie: sid=abcdefgh; x=1", "abcdefgh"],
  [
    "Pass this header: Authorization: Bearer abcdefghijklmnop",
    "abcdefghijklmnop",
  ],
  ['{"password": "blue sky 42"}', "sky 42"],
  ["connect(password='blue sky 42')", "sky 42"],
  ['password: "blue sky 42".', "sky 42"],
  ['password: "blue sky 42", next', "sky 42"],
  ['password: "blue sky 42";', "sky 42"],
  ['password: "blue sky 42"]', "sky 42"],
  ['<db password="blue sky 42"/>', "sky 42"],
  ['**Password: "blue sky 42"**', "sky 42"],
  [`docker run -e "DB_PASSWORD='blue sky 42'" x`, "sky 42"],
  [`bash -c "x --password='blue sky 42'"`, "sky 42"],
  ['password="blue sky 42"|cat', "sky 42"],
  ...Array.from('><*_!?:&#\\"', (suffix) => [
    `password="blue sky 42"${suffix}`,
    "sky 42",
  ]),
  [JSON.stringify({ password: 'ab"c d,e;f|gh' }), "d,e;f|gh"],
  ["passphrase for the NAS: Blue!Sky", "Blue!Sky"],
  ["Passphrase (ssh): correcthorse", "correcthorse"],
  ['the password is "hunter"', "hunter"],
  ["the password is **swordfish**", "swordfish"],
  ["the password is BlueSky", "BlueSky"],
  ['пароль это "сезам"', "сезам"],
  [`API key:\r\n${hex}`, hex],
  [`Token:\r\n${hex}`, hex],
  ["passphrase:\r\ncorrect horse battery", "horse battery"],
  [`API key:\u00a0${hex}`, hex],
  ["--password abc,defghijklmno", "defghijklmno"],
  ["--passphrase abc;defghijklmno", "defghijklmno"],
  ["--token abcdefghi|jklmnop", "jklmnop"],
  ['password: "two words",next', "words"],
  ['SSH_PASS={"password": "demo mixed words 123"}', "mixed words 123"],
  ["password: x hunter2A", "hunter2A"],
  ["password: <your-password>, real one Blue42Sky", "Blue42Sky"],
  ...[
    "key sk-ant-api03-",
    "OPENAI sk-proj-",
    "push with ghp_",
    "github_pat_",
    "zk_",
    "ops_eyJ",
    "xoxb-",
  ].map((prefix) => [prefix + "example".repeat(3), "example"]),
  ["AKIAIOSFODNN7EXAMPLE", "IOSFODNN7"],
  [`bot 123456789:${sample.slice(0, 35)}`, sample.slice(0, 35)],
  ["eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJl", "c2lnbmF0dXJl"],
  [
    "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1r\nZXktdjE=\n-----END OPENSSH PRIVATE KEY-----",
    "ZXktdjE",
  ],
  ["-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\ncut off here", "MIIEvQ"],
  [
    '"-----BEGIN RSA PRIVATE KEY-----\\nMIIEow\\n-----END RSA PRIVATE KEY-----\\n"',
    "MIIEow",
  ],
  ["Authorization: Bearer abcdefghijklmnop", "abcdefghijklmnop"],
  ['-H "authorization: Basic dXNlcjpwYXNz"', "dXNlcjpwYXNz"],
  ["curl -H 'X: Bearer abc123def456ghi'", "abc123def456ghi"],
  ["Cookie: sid=abcdef123; theme=dark", "abcdef123"],
  ["postgres://app:hunter2@db:5432/x", "hunter2"],
  ["https://b.example/a?X-Amz-Signature=deadbeef0123&x=1", "deadbeef0123"],
  ["https://b.example/a?sv=1&sig=Zm9v%2Bbar", "Zm9v"],
  ["https://b.example/cb#access_token=abcd1234efgh", "abcd1234efgh"],
  ["https://hooks.slack.com/services/T000/B000/XXXXyyyy", "XXXXyyyy"],
  ["password: hunter", "hunter"],
  ["Password = 'correct;x'", "correct"],
  ['{"password":"s3cr3t!!"}', "s3cr3t"],
  ["DB_PASSWORD=letmein", "letmein"],
  ["the password is Tr0ub4dor", "Tr0ub4dor"],
  ["password: type `MTY4ODE2` first", "MTY4ODE2"],
  ["пароль: сезам", "сезам"],
  ["mysql --password hunter22", "hunter22"],
  ["MY_API_KEY=abcd1234efgh", "abcd1234efgh"],
  ["client_secret: 'abcd1234efgh'", "abcd1234efgh"],
  ["--token abcd1234efgh", "abcd1234efgh"],
  [`odd one ${sample}`, sample],
  ["**Password:** Blue42Sky", "Blue42Sky"],
  [
    "**Token:** 0a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  [
    "**API key:** 0a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  ["**Пароль:** Blue42Sky", "Blue42Sky"],
  ["- **Password**: `Blue42Sky`", "Blue42Sky"],
  ["Password for the NAS: Blue42Sky", "Blue42Sky"],
  ["Password for the NAS: hunter", "hunter"],
  [
    "API key for storage: 0a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  [
    "Token (admin): 0a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  ["пароль от роутера Blue42Sky", "Blue42Sky"],
  ["пароль от роутера: сезам", "сезам"],
  ["password:\nBlue42Sky", "Blue42Sky"],
  [
    "API key:\n0a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  ["pass: Blue42Sky", "Blue42Sky"],
  ["pw: Blue42Sky", "Blue42Sky"],
  ["SMTP_PASS=Blue42Sky", "Blue42Sky"],
  ["DB_PW=Blue42Sky", "Blue42Sky"],
  ["NAME_PASS=hunter", "hunter"],
  ['{"pass": "Blue42Sky"}', "Blue42Sky"],
  ["tool --pass Blue42Sky", "Blue42Sky"],
  ["password - Blue42Sky", "Blue42Sky"],
  ["пароль - Blue42Sky", "Blue42Sky"],
  ["password -> Blue42Sky", "Blue42Sky"],
  [
    "токен: 0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  [
    "ключ: 0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  ["секрет: Blue42Sky99", "Blue42Sky99"],
  ["curl -u admin:hunter2 http://storage.example", "hunter2"],
  ["sshpass -p Blue42Sky ssh nas", "Blue42Sky"],
  ["mysql -u root -pBlue42Sky db", "Blue42Sky"],
  [
    "| Token | 0a1b2c3d4e5f60718293a4b5c6d7e8f9 |",
    "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
  ],
  ["| password | Blue42Sky |", "Blue42Sky"],
  ["password: 'blue sky 42'", "sky 42"],
  ["passphrase: correct horse battery staple", "horse battery staple"],
  ["JWT_SECRET=supersecret", "supersecret"],
  ["I changed the password to Blue42Sky", "Blue42Sky"],
  ["поменял пароль на Blue42Sky", "Blue42Sky"],
  [`GOCSPX-${sample}`, sample],
];
const harmless = [
  "Tests pass: 25",
  "Pass the checks: everything looks good",
  "Pass the value | unchanged",
  "commit 251bffd0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6 is good",
  "source 730c3964-72e8-47d7-af09-6d506f6e8dde",
  "max_output_tokens: 20000 and tokens: 154M",
  "the password is wrong, 1Password is locked",
  "token: op://vault/item/field",
  // biome-ignore lint/suspicious/noTemplateCurlyInString: literal variable reference
  "export TOKEN=$MY_TOKEN and password: ${PASSWORD}",
  "https://docs.google.com/document/d/1aB3dE5fG7hJ9kL1mN2pQ4rS6tU8vW0xY1zA2bC3d/edit",
  "ED25519 SHA256:aB3dE5fG7hJ9kL1mN2pQ4rS6tU8vW0xY1zA2bC3dEfG",
  "right-silica-box-v2_PETG_AdaptiveSport_0.4mm.gcode",
  "PWD=/work/project",
  "All 25 tests pass in 5 s, the key point is speed, and the secrets stay",
  "Он сказал: всё работает, и токены не тратятся",
];
it.each(secrets)(
  "redacts %s and stays stable on a second pass",
  (text, secret) => {
    const scrub = redactor();
    const result = scrub.clean(text);
    expect(result).not.toContain(secret);
    expect(result).toContain("[secret removed]");
    const count = scrub.removed;
    expect(count).toBeGreaterThan(0);
    expect(scrub.clean(result)).toBe(result);
    expect(scrub.removed).toBe(count);
  },
);
it.each(harmless)("keeps %s", (text) =>
  expect(redactor().clean(text)).toBe(text),
);
it("also removes secret environment values without a label", () => {
  vi.stubEnv("DEMO_API_KEY", "a made up value");
  try {
    expect(redactor().clean("found a made up value")).toBe(
      "found [secret removed]",
    );
  } finally {
    vi.unstubAllEnvs();
  }
});

it("takes the entire password even when symbols look like placeholders or separators", () => {
  const scrub = redactor();
  for (let c = 33; c < 127; c++) {
    const symbol = String.fromCharCode(c);
    const value = `${symbol}ab1${symbol}_,;|/[]$Z3${symbol}`;
    expect(scrub.clean(`password: ${value} next`)).toBe(
      "password: [secret removed] next",
    );
  }
  for (const value of [
    "$ummer2024",
    "/blue42",
    "~~~",
    "{abc}",
    "a,b;c|d",
    "a'bc[d]",
  ]) {
    expect(scrub.clean(`**Password:** ${value}`)).toBe(
      "**Password:** [secret removed]",
    );
  }
  for (const value of ["$NAME", "<placeholder>", "op://vault/item/field"]) {
    expect(scrub.clean(`password: ${value}`)).toBe(`password: ${value}`);
  }
});

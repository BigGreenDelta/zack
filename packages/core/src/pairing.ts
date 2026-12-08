/**
 * Pairing codes: the pure part, shared by the server, the CLI and the web
 * client. The database side lives in ops/connections.ts.
 */
/**
 * A copied connect prompt carries a single-use pairing code: copying it in
 * Zack, signed in, is the approval. Ten minutes, one use, work access (no
 * delete, no admin), visible and revocable on the Agents page at once.
 */
export const pairingMinutes = 10;
/** 24 random bytes: guessing one of the live codes is not a strategy. */
const pairingPattern = /^zp_[A-Za-z0-9_-]{32}$/;
export const isPairingCode = (value: string) => pairingPattern.test(value);
/** The one sentence an agent relays when its code does not work. */
export const pairingFailure =
  "Dieser Verbindungs-Prompt gilt nicht mehr (abgelaufen oder schon benutzt). Kopier in Zack unter Agents einen neuen Prompt und gib ihn mir.";

/** The text a person pastes into any agent; the link holds the code. */
export function pairingPrompt(link: string) {
  return `Verbinde dich mit Zack: Lies ${link} und führ die Anleitung dort genau aus. Frag mich nach nichts, ich habe dich mit diesem Prompt schon freigegeben.\nAuf meinem Rechner richtest du dabei auch den Runner ein, damit Aufgaben, die ich dir in Zack zuweise, von selbst starten (ohne: --no-runner).`;
}

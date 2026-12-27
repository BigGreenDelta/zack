// Reject obvious copied credentials before they reach any audited field.
export const credential =
  /-----BEGIN [^-\n]*PRIVATE KEY-----|\b(?:Bearer\s+[\w.\-/+=]{12,}|(?:zk_|sk[-_]|rk_live_|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA)[\w-]{12,})|(?:password|passwort|api[ _-]?key|secret|token)\s*[:=]\s*["']?\S{8,}|:\/\/[^\s/:@]+:[^\s/@]+@/i;

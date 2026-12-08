/**
 * Why a job ran without a model. `persistent` problems (no key, invalid key,
 * no credit, budget spent) will not go away by retrying soon: callers degrade
 * to what they do without a model.
 */
export type AiProblem =
  | "no_key"
  | "invalid_key"
  | "no_credit"
  | "budget"
  | "outage"
  | "no_model"
  | "refused"
  | "invalid_output"
  | "failed";
export class AiUnavailable extends Error {
  constructor(
    readonly problem: AiProblem,
    message: string,
  ) {
    super(message);
  }
  get persistent() {
    return [
      "no_key",
      "invalid_key",
      "no_credit",
      "budget",
      "no_model",
    ].includes(this.problem);
  }
}
/** Shown on shared surfaces (sources, tasks, Slack): no amounts. */
export const problemText: Record<AiProblem, string> = {
  budget:
    "Das KI-Budget für diesen Monat ist aufgebraucht. Der Inhaber kann es in den Einstellungen erhöhen.",
  no_key:
    "Kein KI-Schlüssel hinterlegt: ANTHROPIC_API_KEY fehlt auf dem Zack-Server.",
  invalid_key:
    "Der KI-Schlüssel wird von Anthropic abgelehnt. Hinterlege einen gültigen ANTHROPIC_API_KEY.",
  no_credit:
    "Das Anthropic-Guthaben ist aufgebraucht. Lade es in der Anthropic Console auf.",
  outage:
    "Anthropic ist gerade nicht erreichbar. Versuch es später noch einmal.",
  no_model:
    "Anthropic bietet gerade kein Modell an, das Zack sicher nutzen kann. Ein Update von Zack behebt das.",
  refused: "Die KI hat diese Auswertung abgelehnt.",
  invalid_output: "Die KI hat kein gültiges Ergebnis geliefert.",
  failed: "Die KI-Anfrage ist fehlgeschlagen. Versuch es später noch einmal.",
};

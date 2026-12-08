import type { OpOutput } from "@zack/core";
import { ideaMoreViews, ideaTabs } from "../shell/views";

export type IdeaListItem = OpOutput<"idea.list">[number];
export type IdeaDetail = OpOutput<"idea.get">;
export type ExperimentItem = OpOutput<"experiment.list">[number];
export type PlaybookItem = OpOutput<"playbook.list">[number];
export type RoundStatus = OpOutput<"idea.round.status">;

export type IdeaStage = IdeaListItem["stage"];
export type IdeaDecision = "bauen" | "geparkt" | "verworfen";
export type DecisionReason = NonNullable<IdeaListItem["decisionReason"]>;
export type AssumptionKind = IdeaDetail["assumptions"][number]["kind"];
export type AssumptionLevel = IdeaDetail["assumptions"][number]["importance"];
export type AssumptionState = IdeaDetail["assumptions"][number]["state"];
export type EvidenceKind = IdeaDetail["evidence"][number]["kind"];
export type EvidenceVerdict = IdeaDetail["evidence"][number]["verdict"];
export type EvidenceStrength = IdeaDetail["evidence"][number]["strength"];
export type ExperimentOutcome = NonNullable<
  IdeaDetail["experiments"][number]["outcome"]
>;

/** Every idea view: the tabs and the ones behind the menu (`shell/views.ts`). */
export const ideaViews = [...ideaTabs, ...ideaMoreViews] as const;
export type IdeaView = (typeof ideaViews)[number];

export const ideaViewLabel: Record<IdeaView, string> = {
  wand: "Wand",
  pipeline: "Pipeline",
  matrix: "Matrix",
  experimente: "Experimente",
  archiv: "Archiv",
  vorlagen: "Vorlagen",
};

export const stageLabel: Record<IdeaStage, string> = {
  funke: "Funke",
  auswahl: "Auswahl",
  validierung: "Validierung",
  bauen: "Bauen",
  geparkt: "Geparkt",
  verworfen: "Verworfen",
};

export const decisionReasonLabel: Record<DecisionReason, string> = {
  kein_akutes_problem: "Kein akutes Problem",
  zahlt_keiner: "Zahlt keiner",
  vertrieb_zu_schwer: "Vertrieb zu schwer",
  technisch_nicht_machbar: "Technisch nicht machbar",
  rechtliche_huerde: "Rechtliche Hürde",
  platzhirsch_zu_stark: "Platzhirsch zu stark",
  passt_nicht_zu_uns: "Passt nicht zu uns",
  anderes: "Anderes",
};

export const decisionReasons = Object.keys(
  decisionReasonLabel,
) as DecisionReason[];

export const assumptionKindLabel: Record<AssumptionKind, string> = {
  wollen: "Wollen sie es?",
  zahlen: "Zahlt es sich aus?",
  bauen: "Können wir es bauen?",
};

export const assumptionStateLabel: Record<AssumptionState, string> = {
  offen: "Offen",
  wird_geprueft: "Wird geprüft",
  bestaetigt: "Bestätigt",
  widerlegt: "Widerlegt",
};

export const evidenceKindLabel: Record<EvidenceKind, string> = {
  gespraech: "Gespräch",
  zahl: "Zahl",
  zusage: "Zusage / LOI / Anzahlung",
  wettbewerber: "Wettbewerber",
  demo: "Demo",
  sonstiges: "Sonstiges",
};

export const evidenceVerdictLabel: Record<EvidenceVerdict, string> = {
  stuetzt: "Stützt",
  widerspricht: "Widerspricht",
  neutral: "Neutral",
};

export const evidenceStrengthLabel: Record<EvidenceStrength, string> = {
  einsatz: "Einsatz",
  meinung: "Meinung",
};

export const outcomeLabel: Record<ExperimentOutcome, string> = {
  bestanden: "Bestanden",
  durchgefallen: "Durchgefallen",
  unklar: "Unklar",
};

export const playbookAssigneeLabel: Record<
  "owner" | "agent" | "nobody",
  string
> = {
  owner: "Verantwortlich",
  agent: "Agent",
  nobody: "Offen",
};

export function ideasForView(
  view: IdeaView,
  activeIdeas: IdeaListItem[],
  allIdeas: IdeaListItem[],
): IdeaListItem[] {
  return view === "archiv" ? allIdeas : activeIdeas;
}

export const ideaId = (num: number) => `I-${num}`;

export function formatShortDate(iso: string | null | undefined) {
  if (!iso) return "";
  const date = new Date(iso.length === 10 ? `${iso}T12:00:00` : iso);
  if (Number.isNaN(date.getTime())) return iso;
  return new Intl.DateTimeFormat("de-DE", {
    day: "numeric",
    month: "short",
    year:
      date.getFullYear() === new Date().getFullYear() ? undefined : "numeric",
  }).format(date);
}

/** Find existing ideas whose words overlap with what the user is typing. */
export function findSimilarIdeas(
  draftTitle: string,
  ideas: IdeaListItem[],
): IdeaListItem[] {
  const words = draftTitle
    .toLowerCase()
    .split(/[^a-z0-9äöüß]+/i)
    .filter((w) => w.length >= 3);
  if (words.length === 0) return [];
  const scored: { idea: IdeaListItem; score: number }[] = [];
  for (const item of ideas) {
    const hay =
      `${item.title} ${item.summary ?? ""} ${item.tags.join(" ")}`.toLowerCase();
    let hits = 0;
    for (const w of words) {
      if (hay.includes(w)) hits++;
    }
    if (
      hits > 0 &&
      (hits >= 2 || (words.length === 1 && hits === 1 && words[0].length >= 4))
    ) {
      scored.push({ idea: item, score: hits / words.length });
    }
  }
  return scored
    .sort((a, b) => b.score - a.score || b.idea.votes - a.idea.votes)
    .slice(0, 4)
    .map((s) => s.idea);
}

/**
 * What the evidence says, in words: one headline and the counts behind it.
 * Only "Einsatz" (money, calendar time, an introduction, real data) counts
 * as proof, so the headline names a direction as proven only when Einsatz
 * points that way. Opinions are named as opinions, and when Einsatz and
 * opinions disagree the headline says so instead of picking one.
 */
export function verdict(summary: {
  einsatz: number;
  meinung: number;
  supports: number;
  contradicts: number;
  einsatzSupports: number;
  einsatzContradicts: number;
}) {
  const { einsatz, meinung, supports, contradicts } = summary;
  const { einsatzSupports: realFor, einsatzContradicts: realAgainst } = summary;
  if (!supports && !contradicts && !einsatz && !meinung)
    return {
      headline: "Noch nichts belegt.",
      detail: "Ein erster Test klärt, ob jemand dafür Zeit oder Geld gibt.",
    };
  const opinionFor = supports - realFor;
  const opinionAgainst = contradicts - realAgainst;
  const detail = `Einsatz: ${realFor} dafür, ${realAgainst} dagegen. Meinung: ${opinionFor} dafür, ${opinionAgainst} dagegen.`;
  // Direction of the real commitments and of the opinions: 1, 0 or -1.
  const real = Math.sign(realFor - realAgainst);
  const opinion = Math.sign(opinionFor - opinionAgainst);
  const headline = (() => {
    // Real commitments on both sides: say so, whatever the opinions think.
    if (real > 0 && realAgainst > 0)
      return "Echter Einsatz spricht überwiegend dafür.";
    if (real < 0 && realFor > 0)
      return "Echter Einsatz spricht überwiegend dagegen.";
    if (real > 0)
      return opinion < 0
        ? "Echter Einsatz spricht dafür, Meinungen dagegen."
        : "Spricht dafür, mit echtem Einsatz.";
    if (real < 0)
      return opinion > 0
        ? "Echter Einsatz spricht dagegen, Meinungen dafür."
        : "Spricht dagegen, mit echtem Einsatz.";
    if (realFor > 0) return "Echter Einsatz hält sich die Waage.";
    if (opinion > 0) return "Spricht dafür, bisher nur als Meinung.";
    if (opinion < 0) return "Spricht eher dagegen, bisher nur als Meinung.";
    return opinionFor > 0 ? "Noch unentschieden." : "Noch kein klares Urteil.";
  })();
  return { headline, detail };
}

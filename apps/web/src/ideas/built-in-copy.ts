import { type Language, languages, t } from "@zack/i18n";
import type { IdeaDetail } from "./model";

const templateNameKeys = [
  "serverPlaybooks.grundausstattung.name",
  "serverPlaybooks.marktWettbewerbscheck.name",
  "serverPlaybooks.bekannteFragen.name",
  "serverPlaybooks.landingpageTest.name",
  "serverPlaybooks.anzeigenPreistest.name",
  "serverPlaybooks.emailOutreach.name",
  "serverPlaybooks.coldCallingB2b.name",
  "serverPlaybooks.prototyp48h.name",
  "serverPlaybooks.vorverkaufPilot.name",
] as const;

const builtInKeys = [
  ...templateNameKeys,
  "webIdeas.nextDecide",
  "webIdeas.nextMarket",
  "webIdeas.nextPilotOrDecide",
  "webIdeas.nextRunning",
  "webIdeas.whyAds",
  "webIdeas.whyAsk",
  "webIdeas.whyDecide",
  "webIdeas.whyFirstMarket",
  "webIdeas.whyLanding",
  "webIdeas.whyMarket",
  "webIdeas.whyPilot",
  "webIdeas.whyPrototype",
  "webIdeas.whyRunning",
] as const;

// Workspaces can already have built-in rows stored with their original German copy.
const builtInText = new Map<string, (typeof builtInKeys)[number]>(
  builtInKeys.flatMap((key) =>
    languages.map((language) => [t(language, key), key] as const),
  ),
);

export function builtInIdeaText(value: string, language: Language) {
  const key = builtInText.get(value);
  return key ? t(language, key) : value;
}

export function localizeIdeaRecommendation(
  step: IdeaDetail["suggestedNextStep"],
  language: Language,
) {
  return {
    ...step,
    label: builtInIdeaText(step.label, language),
    reason: builtInIdeaText(step.reason, language),
  };
}

const templateKeys = [
  ...templateNameKeys,
  "serverPlaybooks.grundausstattung.whenToUse",
  "serverPlaybooks.grundausstattung.hypothesisTemplate",
  "serverPlaybooks.grundausstattung.metric",
  "serverPlaybooks.grundausstattung.defaultThreshold",
  "serverPlaybooks.grundausstattung.durationLabel",
  "serverPlaybooks.grundausstattung.step1.title",
  "serverPlaybooks.grundausstattung.step1.body",
  "serverPlaybooks.grundausstattung.step2.title",
  "serverPlaybooks.grundausstattung.step2.body",
  "serverPlaybooks.grundausstattung.step3.title",
  "serverPlaybooks.grundausstattung.step3.body",
  "serverPlaybooks.grundausstattung.step4.title",
  "serverPlaybooks.grundausstattung.step4.body",
  "serverPlaybooks.grundausstattung.step5.title",
  "serverPlaybooks.grundausstattung.step5.body",
  "serverPlaybooks.grundausstattung.step6.title",
  "serverPlaybooks.grundausstattung.step6.body",
  "serverPlaybooks.grundausstattung.step7.title",
  "serverPlaybooks.grundausstattung.step7.body",
  "serverPlaybooks.marktWettbewerbscheck.whenToUse",
  "serverPlaybooks.marktWettbewerbscheck.hypothesisTemplate",
  "serverPlaybooks.marktWettbewerbscheck.metric",
  "serverPlaybooks.marktWettbewerbscheck.defaultThreshold",
  "serverPlaybooks.marktWettbewerbscheck.durationLabel",
  "serverPlaybooks.marktWettbewerbscheck.step1.title",
  "serverPlaybooks.marktWettbewerbscheck.step1.body",
  "serverPlaybooks.marktWettbewerbscheck.step2.title",
  "serverPlaybooks.marktWettbewerbscheck.step2.body",
  "serverPlaybooks.marktWettbewerbscheck.step3.title",
  "serverPlaybooks.marktWettbewerbscheck.step3.body",
  "serverPlaybooks.marktWettbewerbscheck.step4.title",
  "serverPlaybooks.marktWettbewerbscheck.step4.body",
  "serverPlaybooks.bekannteFragen.whenToUse",
  "serverPlaybooks.bekannteFragen.hypothesisTemplate",
  "serverPlaybooks.bekannteFragen.metric",
  "serverPlaybooks.bekannteFragen.defaultThreshold",
  "serverPlaybooks.bekannteFragen.durationLabel",
  "serverPlaybooks.bekannteFragen.step1.title",
  "serverPlaybooks.bekannteFragen.step1.body",
  "serverPlaybooks.bekannteFragen.step2.title",
  "serverPlaybooks.bekannteFragen.step2.body",
  "serverPlaybooks.bekannteFragen.step3.title",
  "serverPlaybooks.bekannteFragen.step3.body",
  "serverPlaybooks.bekannteFragen.step4.title",
  "serverPlaybooks.bekannteFragen.step4.body",
  "serverPlaybooks.landingpageTest.whenToUse",
  "serverPlaybooks.landingpageTest.hypothesisTemplate",
  "serverPlaybooks.landingpageTest.metric",
  "serverPlaybooks.landingpageTest.defaultThreshold",
  "serverPlaybooks.landingpageTest.durationLabel",
  "serverPlaybooks.landingpageTest.step1.title",
  "serverPlaybooks.landingpageTest.step1.body",
  "serverPlaybooks.landingpageTest.step2.title",
  "serverPlaybooks.landingpageTest.step2.body",
  "serverPlaybooks.landingpageTest.step3.title",
  "serverPlaybooks.landingpageTest.step3.body",
  "serverPlaybooks.landingpageTest.step4.title",
  "serverPlaybooks.landingpageTest.step4.body",
  "serverPlaybooks.landingpageTest.step5.title",
  "serverPlaybooks.landingpageTest.step5.body",
  "serverPlaybooks.anzeigenPreistest.whenToUse",
  "serverPlaybooks.anzeigenPreistest.hypothesisTemplate",
  "serverPlaybooks.anzeigenPreistest.metric",
  "serverPlaybooks.anzeigenPreistest.defaultThreshold",
  "serverPlaybooks.anzeigenPreistest.durationLabel",
  "serverPlaybooks.anzeigenPreistest.step1.title",
  "serverPlaybooks.anzeigenPreistest.step1.body",
  "serverPlaybooks.anzeigenPreistest.step2.title",
  "serverPlaybooks.anzeigenPreistest.step2.body",
  "serverPlaybooks.anzeigenPreistest.step3.title",
  "serverPlaybooks.anzeigenPreistest.step3.body",
  "serverPlaybooks.anzeigenPreistest.step4.title",
  "serverPlaybooks.anzeigenPreistest.step4.body",
  "serverPlaybooks.emailOutreach.whenToUse",
  "serverPlaybooks.emailOutreach.hypothesisTemplate",
  "serverPlaybooks.emailOutreach.metric",
  "serverPlaybooks.emailOutreach.defaultThreshold",
  "serverPlaybooks.emailOutreach.durationLabel",
  "serverPlaybooks.emailOutreach.notice",
  "serverPlaybooks.emailOutreach.step1.title",
  "serverPlaybooks.emailOutreach.step1.body",
  "serverPlaybooks.emailOutreach.step2.title",
  "serverPlaybooks.emailOutreach.step2.body",
  "serverPlaybooks.emailOutreach.step3.title",
  "serverPlaybooks.emailOutreach.step3.body",
  "serverPlaybooks.emailOutreach.step4.title",
  "serverPlaybooks.emailOutreach.step4.body",
  "serverPlaybooks.emailOutreach.step5.title",
  "serverPlaybooks.emailOutreach.step5.body",
  "serverPlaybooks.coldCallingB2b.whenToUse",
  "serverPlaybooks.coldCallingB2b.hypothesisTemplate",
  "serverPlaybooks.coldCallingB2b.metric",
  "serverPlaybooks.coldCallingB2b.defaultThreshold",
  "serverPlaybooks.coldCallingB2b.durationLabel",
  "serverPlaybooks.coldCallingB2b.notice",
  "serverPlaybooks.coldCallingB2b.step1.title",
  "serverPlaybooks.coldCallingB2b.step1.body",
  "serverPlaybooks.coldCallingB2b.step2.title",
  "serverPlaybooks.coldCallingB2b.step2.body",
  "serverPlaybooks.coldCallingB2b.step3.title",
  "serverPlaybooks.coldCallingB2b.step3.body",
  "serverPlaybooks.coldCallingB2b.step4.title",
  "serverPlaybooks.coldCallingB2b.step4.body",
  "serverPlaybooks.prototyp48h.whenToUse",
  "serverPlaybooks.prototyp48h.hypothesisTemplate",
  "serverPlaybooks.prototyp48h.metric",
  "serverPlaybooks.prototyp48h.defaultThreshold",
  "serverPlaybooks.prototyp48h.durationLabel",
  "serverPlaybooks.prototyp48h.step1.title",
  "serverPlaybooks.prototyp48h.step1.body",
  "serverPlaybooks.prototyp48h.step2.title",
  "serverPlaybooks.prototyp48h.step2.body",
  "serverPlaybooks.prototyp48h.step3.title",
  "serverPlaybooks.prototyp48h.step3.body",
  "serverPlaybooks.prototyp48h.step4.title",
  "serverPlaybooks.prototyp48h.step4.body",
  "serverPlaybooks.vorverkaufPilot.whenToUse",
  "serverPlaybooks.vorverkaufPilot.hypothesisTemplate",
  "serverPlaybooks.vorverkaufPilot.metric",
  "serverPlaybooks.vorverkaufPilot.defaultThreshold",
  "serverPlaybooks.vorverkaufPilot.durationLabel",
  "serverPlaybooks.vorverkaufPilot.step1.title",
  "serverPlaybooks.vorverkaufPilot.step1.body",
  "serverPlaybooks.vorverkaufPilot.step2.title",
  "serverPlaybooks.vorverkaufPilot.step2.body",
  "serverPlaybooks.vorverkaufPilot.step3.title",
  "serverPlaybooks.vorverkaufPilot.step3.body",
  "serverPlaybooks.vorverkaufPilot.step4.title",
  "serverPlaybooks.vorverkaufPilot.step4.body",
  "serverPlaybooks.vorverkaufPilot.step5.title",
  "serverPlaybooks.vorverkaufPilot.step5.body",
] as const;

// Built-in rows can contain either catalogue language after an edit.
// Keep custom text and custom templates as stored.
const templateText = new Map(
  templateKeys.flatMap((key) =>
    languages.map((language) => [t(language, key), key] as const),
  ),
);

type Template = {
  builtIn: boolean;
  name: string;
  durationLabel: string;
  whenToUse: string;
  hypothesisTemplate: string;
  metric: string;
  defaultThreshold: string;
  notice: string | null;
  steps: { title: string; body?: string | null }[];
};

export function localizePlaybook<T extends Template>(
  playbook: T,
  language: Language,
): T {
  if (!playbook.builtIn) return playbook;
  const text = (value: string) => {
    const key = templateText.get(value);
    return key ? t(language, key) : value;
  };
  return {
    ...playbook,
    name: text(playbook.name),
    durationLabel: text(playbook.durationLabel),
    whenToUse: text(playbook.whenToUse),
    hypothesisTemplate: text(playbook.hypothesisTemplate),
    metric: text(playbook.metric),
    defaultThreshold: text(playbook.defaultThreshold),
    notice: playbook.notice === null ? null : text(playbook.notice),
    steps: playbook.steps.map((step) => ({
      ...step,
      title: text(step.title),
      ...(step.body == null ? {} : { body: text(step.body) }),
    })),
  };
}

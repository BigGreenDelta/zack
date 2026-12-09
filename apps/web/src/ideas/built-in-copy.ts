import { type Language, t } from "@zack/i18n";
import type { IdeaDetail, PlaybookItem } from "./model";

const builtInKeys = [
  "webIdeas.nextDecide",
  "webIdeas.nextMarket",
  "webIdeas.nextPilotOrDecide",
  "webIdeas.nextRunning",
  "webIdeas.templateAnzeigenPreistestDefaultThreshold",
  "webIdeas.templateAnzeigenPreistestHypothesisTemplate",
  "webIdeas.templateAnzeigenPreistestMetric",
  "webIdeas.templateAnzeigenPreistestName",
  "webIdeas.templateAnzeigenPreistestStep1",
  "webIdeas.templateAnzeigenPreistestStep2",
  "webIdeas.templateAnzeigenPreistestStep3",
  "webIdeas.templateAnzeigenPreistestStep4",
  "webIdeas.templateAnzeigenPreistestWhenToUse",
  "webIdeas.templateBekannteFragenDefaultThreshold",
  "webIdeas.templateBekannteFragenDurationLabel",
  "webIdeas.templateBekannteFragenHypothesisTemplate",
  "webIdeas.templateBekannteFragenMetric",
  "webIdeas.templateBekannteFragenName",
  "webIdeas.templateBekannteFragenStep1",
  "webIdeas.templateBekannteFragenStep2",
  "webIdeas.templateBekannteFragenStep3",
  "webIdeas.templateBekannteFragenStep4",
  "webIdeas.templateBekannteFragenWhenToUse",
  "webIdeas.templateColdCallingB2BDefaultThreshold",
  "webIdeas.templateColdCallingB2BDurationLabel",
  "webIdeas.templateColdCallingB2BHypothesisTemplate",
  "webIdeas.templateColdCallingB2BMetric",
  "webIdeas.templateColdCallingB2BName",
  "webIdeas.templateColdCallingB2BNotice",
  "webIdeas.templateColdCallingB2BStep1",
  "webIdeas.templateColdCallingB2BStep2",
  "webIdeas.templateColdCallingB2BStep3",
  "webIdeas.templateColdCallingB2BStep4",
  "webIdeas.templateColdCallingB2BWhenToUse",
  "webIdeas.templateEmailOutreachDefaultThreshold",
  "webIdeas.templateEmailOutreachDurationLabel",
  "webIdeas.templateEmailOutreachHypothesisTemplate",
  "webIdeas.templateEmailOutreachMetric",
  "webIdeas.templateEmailOutreachName",
  "webIdeas.templateEmailOutreachNotice",
  "webIdeas.templateEmailOutreachStep1",
  "webIdeas.templateEmailOutreachStep2",
  "webIdeas.templateEmailOutreachStep3",
  "webIdeas.templateEmailOutreachStep4",
  "webIdeas.templateEmailOutreachStep5",
  "webIdeas.templateEmailOutreachWhenToUse",
  "webIdeas.templateGrundausstattungDefaultThreshold",
  "webIdeas.templateGrundausstattungDurationLabel",
  "webIdeas.templateGrundausstattungHypothesisTemplate",
  "webIdeas.templateGrundausstattungMetric",
  "webIdeas.templateGrundausstattungName",
  "webIdeas.templateGrundausstattungStep1",
  "webIdeas.templateGrundausstattungStep2",
  "webIdeas.templateGrundausstattungStep3",
  "webIdeas.templateGrundausstattungStep4",
  "webIdeas.templateGrundausstattungStep5",
  "webIdeas.templateGrundausstattungStep6",
  "webIdeas.templateGrundausstattungStep7",
  "webIdeas.templateGrundausstattungWhenToUse",
  "webIdeas.templateLandingpageTestDefaultThreshold",
  "webIdeas.templateLandingpageTestDurationLabel",
  "webIdeas.templateLandingpageTestHypothesisTemplate",
  "webIdeas.templateLandingpageTestMetric",
  "webIdeas.templateLandingpageTestName",
  "webIdeas.templateLandingpageTestStep1",
  "webIdeas.templateLandingpageTestStep2",
  "webIdeas.templateLandingpageTestStep3",
  "webIdeas.templateLandingpageTestStep4",
  "webIdeas.templateLandingpageTestStep5",
  "webIdeas.templateLandingpageTestWhenToUse",
  "webIdeas.templateMarktWettbewerbscheckDefaultThreshold",
  "webIdeas.templateMarktWettbewerbscheckDurationLabel",
  "webIdeas.templateMarktWettbewerbscheckHypothesisTemplate",
  "webIdeas.templateMarktWettbewerbscheckMetric",
  "webIdeas.templateMarktWettbewerbscheckName",
  "webIdeas.templateMarktWettbewerbscheckStep1",
  "webIdeas.templateMarktWettbewerbscheckStep2",
  "webIdeas.templateMarktWettbewerbscheckStep3",
  "webIdeas.templateMarktWettbewerbscheckStep4",
  "webIdeas.templateMarktWettbewerbscheckWhenToUse",
  "webIdeas.templatePrototyp48HDefaultThreshold",
  "webIdeas.templatePrototyp48HDurationLabel",
  "webIdeas.templatePrototyp48HHypothesisTemplate",
  "webIdeas.templatePrototyp48HMetric",
  "webIdeas.templatePrototyp48HName",
  "webIdeas.templatePrototyp48HStep1",
  "webIdeas.templatePrototyp48HStep2",
  "webIdeas.templatePrototyp48HStep3",
  "webIdeas.templatePrototyp48HStep4",
  "webIdeas.templatePrototyp48HWhenToUse",
  "webIdeas.templateVorverkaufPilotDefaultThreshold",
  "webIdeas.templateVorverkaufPilotDurationLabel",
  "webIdeas.templateVorverkaufPilotHypothesisTemplate",
  "webIdeas.templateVorverkaufPilotMetric",
  "webIdeas.templateVorverkaufPilotName",
  "webIdeas.templateVorverkaufPilotStep1",
  "webIdeas.templateVorverkaufPilotStep2",
  "webIdeas.templateVorverkaufPilotStep3",
  "webIdeas.templateVorverkaufPilotStep4",
  "webIdeas.templateVorverkaufPilotStep5",
  "webIdeas.templateVorverkaufPilotWhenToUse",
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
  builtInKeys.map((key) => [t("de", key), key]),
);

export function builtInIdeaText(value: string, language: Language) {
  const key = builtInText.get(value);
  return key ? t(language, key) : value;
}

export function experimentDisplayText(
  value: string,
  playbookSlug: string | null | undefined,
  language: Language,
) {
  return playbookSlug ? builtInIdeaText(value, language) : value;
}

export function localizePlaybook(
  playbook: PlaybookItem,
  language: Language,
): PlaybookItem {
  if (!playbook.builtIn || language === "de") return playbook;
  const text = (value: string) => builtInIdeaText(value, language);
  return {
    ...playbook,
    name: text(playbook.name),
    durationLabel: text(playbook.durationLabel),
    whenToUse: text(playbook.whenToUse),
    hypothesisTemplate: text(playbook.hypothesisTemplate),
    metric: text(playbook.metric),
    defaultThreshold: text(playbook.defaultThreshold),
    notice: playbook.notice ? text(playbook.notice) : null,
    steps: playbook.steps.map((step) => ({ ...step, title: text(step.title) })),
  };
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

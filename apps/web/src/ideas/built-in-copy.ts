import { type Language, languages, t } from "@zack/i18n";
import type { IdeaDetail } from "./model";

const templateNameKeys = [
  "webIdeas.templateAnzeigenPreistestName",
  "webIdeas.templateBekannteFragenName",
  "webIdeas.templateColdCallingB2BName",
  "webIdeas.templateEmailOutreachName",
  "webIdeas.templateGrundausstattungName",
  "webIdeas.templateLandingpageTestName",
  "webIdeas.templateMarktWettbewerbscheckName",
  "webIdeas.templatePrototyp48HName",
  "webIdeas.templateVorverkaufPilotName",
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
  builtInKeys.map((key) => [t("de", key), key]),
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
  "webIdeas.templateAnzeigenPreistestDefaultThreshold",
  "webIdeas.templateAnzeigenPreistestHypothesisTemplate",
  "webIdeas.templateAnzeigenPreistestMetric",
  "webIdeas.templateAnzeigenPreistestStep1",
  "webIdeas.templateAnzeigenPreistestStep1Body",
  "webIdeas.templateAnzeigenPreistestStep2",
  "webIdeas.templateAnzeigenPreistestStep2Body",
  "webIdeas.templateAnzeigenPreistestStep3",
  "webIdeas.templateAnzeigenPreistestStep3Body",
  "webIdeas.templateAnzeigenPreistestStep4",
  "webIdeas.templateAnzeigenPreistestStep4Body",
  "webIdeas.templateAnzeigenPreistestWhenToUse",
  "webIdeas.templateBekannteFragenDefaultThreshold",
  "webIdeas.templateBekannteFragenDurationLabel",
  "webIdeas.templateBekannteFragenHypothesisTemplate",
  "webIdeas.templateBekannteFragenMetric",
  "webIdeas.templateBekannteFragenStep1",
  "webIdeas.templateBekannteFragenStep1Body",
  "webIdeas.templateBekannteFragenStep2",
  "webIdeas.templateBekannteFragenStep2Body",
  "webIdeas.templateBekannteFragenStep3",
  "webIdeas.templateBekannteFragenStep3Body",
  "webIdeas.templateBekannteFragenStep4",
  "webIdeas.templateBekannteFragenStep4Body",
  "webIdeas.templateBekannteFragenWhenToUse",
  "webIdeas.templateColdCallingB2BDefaultThreshold",
  "webIdeas.templateColdCallingB2BDurationLabel",
  "webIdeas.templateColdCallingB2BHypothesisTemplate",
  "webIdeas.templateColdCallingB2BMetric",
  "webIdeas.templateColdCallingB2BNotice",
  "webIdeas.templateColdCallingB2BStep1",
  "webIdeas.templateColdCallingB2BStep1Body",
  "webIdeas.templateColdCallingB2BStep2",
  "webIdeas.templateColdCallingB2BStep2Body",
  "webIdeas.templateColdCallingB2BStep3",
  "webIdeas.templateColdCallingB2BStep3Body",
  "webIdeas.templateColdCallingB2BStep4",
  "webIdeas.templateColdCallingB2BStep4Body",
  "webIdeas.templateColdCallingB2BWhenToUse",
  "webIdeas.templateEmailOutreachDefaultThreshold",
  "webIdeas.templateEmailOutreachDurationLabel",
  "webIdeas.templateEmailOutreachHypothesisTemplate",
  "webIdeas.templateEmailOutreachMetric",
  "webIdeas.templateEmailOutreachNotice",
  "webIdeas.templateEmailOutreachStep1",
  "webIdeas.templateEmailOutreachStep1Body",
  "webIdeas.templateEmailOutreachStep2",
  "webIdeas.templateEmailOutreachStep2Body",
  "webIdeas.templateEmailOutreachStep3",
  "webIdeas.templateEmailOutreachStep3Body",
  "webIdeas.templateEmailOutreachStep4",
  "webIdeas.templateEmailOutreachStep4Body",
  "webIdeas.templateEmailOutreachStep5",
  "webIdeas.templateEmailOutreachStep5Body",
  "webIdeas.templateEmailOutreachWhenToUse",
  "webIdeas.templateGrundausstattungDefaultThreshold",
  "webIdeas.templateGrundausstattungDurationLabel",
  "webIdeas.templateGrundausstattungHypothesisTemplate",
  "webIdeas.templateGrundausstattungMetric",
  "webIdeas.templateGrundausstattungStep1",
  "webIdeas.templateGrundausstattungStep1Body",
  "webIdeas.templateGrundausstattungStep2",
  "webIdeas.templateGrundausstattungStep2Body",
  "webIdeas.templateGrundausstattungStep3",
  "webIdeas.templateGrundausstattungStep3Body",
  "webIdeas.templateGrundausstattungStep4",
  "webIdeas.templateGrundausstattungStep4Body",
  "webIdeas.templateGrundausstattungStep5",
  "webIdeas.templateGrundausstattungStep5Body",
  "webIdeas.templateGrundausstattungStep6",
  "webIdeas.templateGrundausstattungStep6Body",
  "webIdeas.templateGrundausstattungStep7",
  "webIdeas.templateGrundausstattungStep7Body",
  "webIdeas.templateGrundausstattungWhenToUse",
  "webIdeas.templateLandingpageTestDefaultThreshold",
  "webIdeas.templateLandingpageTestDurationLabel",
  "webIdeas.templateLandingpageTestHypothesisTemplate",
  "webIdeas.templateLandingpageTestMetric",
  "webIdeas.templateLandingpageTestStep1",
  "webIdeas.templateLandingpageTestStep1Body",
  "webIdeas.templateLandingpageTestStep2",
  "webIdeas.templateLandingpageTestStep2Body",
  "webIdeas.templateLandingpageTestStep3",
  "webIdeas.templateLandingpageTestStep3Body",
  "webIdeas.templateLandingpageTestStep4",
  "webIdeas.templateLandingpageTestStep4Body",
  "webIdeas.templateLandingpageTestStep5",
  "webIdeas.templateLandingpageTestStep5Body",
  "webIdeas.templateLandingpageTestWhenToUse",
  "webIdeas.templateMarktWettbewerbscheckDefaultThreshold",
  "webIdeas.templateMarktWettbewerbscheckDurationLabel",
  "webIdeas.templateMarktWettbewerbscheckHypothesisTemplate",
  "webIdeas.templateMarktWettbewerbscheckMetric",
  "webIdeas.templateMarktWettbewerbscheckStep1",
  "webIdeas.templateMarktWettbewerbscheckStep1Body",
  "webIdeas.templateMarktWettbewerbscheckStep2",
  "webIdeas.templateMarktWettbewerbscheckStep2Body",
  "webIdeas.templateMarktWettbewerbscheckStep3",
  "webIdeas.templateMarktWettbewerbscheckStep3Body",
  "webIdeas.templateMarktWettbewerbscheckStep4",
  "webIdeas.templateMarktWettbewerbscheckStep4Body",
  "webIdeas.templateMarktWettbewerbscheckWhenToUse",
  "webIdeas.templatePrototyp48HDefaultThreshold",
  "webIdeas.templatePrototyp48HDurationLabel",
  "webIdeas.templatePrototyp48HHypothesisTemplate",
  "webIdeas.templatePrototyp48HMetric",
  "webIdeas.templatePrototyp48HStep1",
  "webIdeas.templatePrototyp48HStep1Body",
  "webIdeas.templatePrototyp48HStep2",
  "webIdeas.templatePrototyp48HStep2Body",
  "webIdeas.templatePrototyp48HStep3",
  "webIdeas.templatePrototyp48HStep3Body",
  "webIdeas.templatePrototyp48HStep4",
  "webIdeas.templatePrototyp48HStep4Body",
  "webIdeas.templatePrototyp48HWhenToUse",
  "webIdeas.templateVorverkaufPilotDefaultThreshold",
  "webIdeas.templateVorverkaufPilotDurationLabel",
  "webIdeas.templateVorverkaufPilotHypothesisTemplate",
  "webIdeas.templateVorverkaufPilotMetric",
  "webIdeas.templateVorverkaufPilotStep1",
  "webIdeas.templateVorverkaufPilotStep1Body",
  "webIdeas.templateVorverkaufPilotStep2",
  "webIdeas.templateVorverkaufPilotStep2Body",
  "webIdeas.templateVorverkaufPilotStep3",
  "webIdeas.templateVorverkaufPilotStep3Body",
  "webIdeas.templateVorverkaufPilotStep4",
  "webIdeas.templateVorverkaufPilotStep4Body",
  "webIdeas.templateVorverkaufPilotStep5",
  "webIdeas.templateVorverkaufPilotStep5Body",
  "webIdeas.templateVorverkaufPilotWhenToUse",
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

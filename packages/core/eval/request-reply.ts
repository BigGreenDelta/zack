/** Run with a separate provider key. The AI ledger caps the run at $0.15. */
import {
  type AgentModel,
  classifyRequestReply,
  createAgentModel,
} from "../src/agent/index.ts";
import { workspaceSettings } from "../src/ai/models.ts";
import { aiProvider } from "../src/ai/provider.ts";
import * as schema from "../src/db/schema.ts";
import { createTestDb } from "../src/db/testing.ts";

const staging = {
  question: "Where should I deploy this build?",
  options: ["Use staging", "Skip the deployment"],
  recommended: "Use staging",
};
const release = {
  question: "Sollen wir die neue Version heute veröffentlichen?",
  options: ["Heute veröffentlichen", "Auf morgen verschieben"],
  recommended: "Auf morgen verschieben",
};
const contact = {
  question: "Who should review the invoice?",
  options: [],
  recommended: "",
};
const date = {
  question: "Wann kann ich den Import starten?",
  options: [],
  recommended: "",
};
const cases = [
  [staging, "Which environment do you mean", "follow_up"],
  [staging, "Use staging, okay?", "answer"],
  [staging, "Skip it this time.", "answer"],
  [staging, "Maybe staging. Let me check first.", "follow_up"],
  [staging, "Does staging have customer data?", "follow_up"],
  [staging, "Go with your recommendation.", "answer"],
  [release, "Heute noch raus damit, ja?", "answer"],
  [release, "Lieber morgen.", "answer"],
  [release, "Wie lange dauert der Rollout", "follow_up"],
  [release, "Mal sehen, bin noch im Zug.", "follow_up"],
  [release, "Die zweite Option bitte.", "answer"],
  [release, "Ich frage erst Anna.", "follow_up"],
  [contact, "Send it to Max in Finance.", "answer"],
  [contact, "Which invoice", "follow_up"],
  [contact, "Yes.", "follow_up"],
  [contact, "I'll review it myself.", "answer"],
  [date, "Morgen ab 9 Uhr.", "answer"],
  [date, "Ist das Backup schon fertig?", "follow_up"],
  [date, "Starte bitte jetzt, ok?", "answer"],
  [date, "Danke fürs Nachfragen.", "follow_up"],
] as const;

if (!aiProvider()) {
  console.log("Skipped: no eval key in the environment.");
} else {
  const database = await createTestDb();
  try {
    await workspaceSettings(database.db);
    await database.db
      .update(schema.workspaceSetting)
      .set({ aiBudgetCents: 15 });
    const model = createAgentModel(database.db);
    if (!model) throw new Error("Missing provider");
    const failures: string[] = [];
    for (const [question, reply, expected] of cases) {
      // A transport failure also returns follow_up. Never grade that fallback as correct.
      let valid = false;
      const observed: AgentModel = {
        async respond(input, signal) {
          const result = await model.respond(input, signal);
          const output = result.content
            .map((block) => (block.type === "text" ? block.text : ""))
            .join("");
          const parsed = JSON.parse(output);
          valid =
            result.stopReason === "end_turn" &&
            Object.keys(parsed).length === 1 &&
            ["answer", "follow_up"].includes(parsed.kind);
          return result;
        },
      };
      const result = await classifyRequestReply(
        observed,
        { ...question, reply },
        15000,
      );
      if (!valid || result.kind !== expected)
        failures.push(
          `${reply} → ${valid ? result.kind : "unavailable"} (expected ${expected})`,
        );
    }
    console.log(`${cases.length - failures.length}/${cases.length} correct`);
    if (failures.length) throw new Error(failures.join("\n"));
  } finally {
    await database.close();
  }
}

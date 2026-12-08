import type { AgentCard } from "@zack/core/agent";
import type { Block } from "./client";
import { escapeSlack } from "./client";
import type { SlackConfig } from "./config";

export function taskUrl(config: SlackConfig, num: number) {
  const url = new URL(config.appUrl);
  url.pathname = "/";
  url.search = new URLSearchParams({ t: String(num) }).toString();
  return url.toString();
}
export function docUrl(config: SlackConfig, slug: string) {
  const url = new URL(config.appUrl);
  url.pathname = `/wiki/${encodeURIComponent(slug)}`;
  url.search = "";
  return url.toString();
}

/** Turns bare task references into Markdown links, leaving existing links alone. */
export function linkTasks(text: string, config: SlackConfig) {
  return text.replace(
    /(\[[^\]]*\]\([^)]*\))|(?<![\w/[-])Z-(\d{1,9})\b(?!\]|\()/g,
    (_match, link: string | undefined, num: string | undefined) =>
      link ? link : `[Z-${num}](${taskUrl(config, Number(num))})`,
  );
}

/** Markdown answer as plain notification text: links keep their label. */
export function plainText(markdown: string) {
  return escapeSlack(
    markdown
      .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/\*\*([^*]+)\*\*/g, "$1")
      .slice(0, 3_000),
  );
}

export function mrkdwnTask(
  config: SlackConfig,
  task: { num: number; title: string },
) {
  return `<${taskUrl(config, task.num)}|Z-${task.num}> ${escapeSlack(task.title.replace(/\s+/g, " "))}`;
}

const button = (
  text: string,
  actionId: string,
  value: string,
  style?: "primary" | "danger",
) => ({
  type: "button",
  text: { type: "plain_text", text, emoji: false },
  action_id: actionId,
  value,
  ...(style ? { style } : {}),
});

/** One section plus yes/no buttons. The block id lets a click replace exactly this row. */
export function actionRow(
  id: string,
  text: string,
  yes: string,
  no?: string,
  style?: "primary" | "danger",
  full = false,
): Block[] {
  return [
    {
      type: "section",
      block_id: `txt:${id}`,
      text: { type: "mrkdwn", text },
    },
    {
      type: "actions",
      block_id: `act:${id}`,
      elements: [
        button(yes, "zack:yes", id, style),
        ...(no ? [button(no, "zack:no", id)] : []),
        // The preview shortened or reflowed a value: show all of it first.
        ...(full ? [button("Ganz ansehen", "zack:view", id)] : []),
      ],
    },
  ];
}

/** What the click will write, from the stored action, under the card's label. */
function detailed(label: string, card: AgentCard) {
  if (card.kind !== "action" || !card.detail) return label;
  const lines = card.detail
    .split("\n")
    .map((line) => `> ${escapeSlack(line)}`)
    .join("\n");
  return `${label}\n${lines}`.slice(0, 2_900);
}

export function cardBlocks(cards: AgentCard[], config: SlackConfig) {
  const blocks: Block[] = [];
  for (const card of cards.slice(0, 12)) {
    if (card.kind === "draft")
      blocks.push(
        ...actionRow(
          card.action,
          `*Entwurf* ${mrkdwnTask(config, card)}`,
          "Übernehmen",
          "Verwerfen",
          "primary",
        ),
      );
    else if (card.mode === "undo")
      blocks.push(
        ...actionRow(card.action, `✓ ${escapeSlack(card.label)}`, "Rückgängig"),
      );
    else if (card.mode === "confirm")
      blocks.push(
        ...actionRow(
          card.action,
          detailed(`*Bestätigen:* ${escapeSlack(card.label)}`, card),
          "Bestätigen",
          "Abbrechen",
          "danger",
          card.full,
        ),
      );
    else
      blocks.push(
        ...actionRow(
          card.action,
          detailed(`*Vorschlag:* ${escapeSlack(card.label)}`, card),
          card.mode === "suggestion" ? "Übernehmen" : "Ausführen",
          "Ablehnen",
          "primary",
          card.kind === "action" && card.full,
        ),
      );
  }
  if (cards.length > 12)
    blocks.push({
      type: "context",
      elements: [
        {
          type: "mrkdwn",
          text: `Noch ${cards.length - 12} weitere im Zack-Posteingang.`,
        },
      ],
    });
  return blocks;
}

export function answerBlocks(
  answer: string,
  cards: AgentCard[],
  config: SlackConfig,
): Block[] {
  return [
    { type: "markdown", text: linkTasks(answer, config).slice(0, 11_000) },
    ...cardBlocks(cards, config),
  ];
}

export function retryBlocks(jobId: string): Block[] {
  return [
    {
      type: "section",
      text: {
        type: "mrkdwn",
        text: "Das hat nicht geklappt. Nichts wurde doppelt ausgeführt.",
      },
    },
    {
      type: "actions",
      block_id: `retry:${jobId}`,
      elements: [button("Nochmal versuchen", "zack:retry", jobId, "primary")],
    },
  ];
}

export const context = (text: string): Block => ({
  type: "context",
  elements: [{ type: "mrkdwn", text }],
});

/** Replaces the clicked row with one line saying who did what. */
export function resolveRow(
  blocks: Block[] | undefined,
  id: string,
  line: string,
) {
  if (!blocks) return undefined;
  return blocks.flatMap((block) => {
    if (block.block_id === `act:${id}`) return [context(line)];
    return [block];
  });
}

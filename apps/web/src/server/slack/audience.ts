import {
  type Db,
  type Language,
  nobody,
  readFor,
  referencesIn,
  textReference,
} from "@zack/core";
import type { AgentCard } from "@zack/core/agent";
import { t } from "@zack/i18n";

/** A channel can include people outside the requester's projects. Check
 * generated keys again at delivery, including on a retry of a saved turn.
 * Unknown words stay prose. Never substitute numbers into a consent card. */
export async function forAudience(
  db: Db,
  requester: string,
  direct: boolean,
  text: string,
  cards: AgentCard[] = [],
) {
  const corpus = [
    text,
    ...cards.map((card) =>
      card.kind === "draft"
        ? `Z-${card.num} ${card.title}`
        : `${card.label}\n${card.detail ?? ""}`,
    ),
  ].join("\n");
  const own = corpus.match(textReference)
    ? await readFor(db, requester, (db) => referencesIn(db, corpus))
    : new Map<string, { num: number; key: string }>();
  const refs =
    direct || !own.size
      ? own
      : await readFor(db, nobody, (db) => referencesIn(db, corpus));
  const redact = (value: string) =>
    value.replace(textReference, (word) => {
      const ref = word.toUpperCase();
      return own.has(ref) && !refs.has(ref) ? "…" : word;
    });
  const visible = cards.flatMap((card): AgentCard[] => {
    if (card.kind === "draft") {
      const row = refs.get(`Z-${card.num}`);
      return row ? [{ ...card, key: row.key }] : [];
    }
    if (
      redact(card.label) !== card.label ||
      (card.detail && redact(card.detail) !== card.detail)
    )
      return [];
    return [card];
  });
  const reply = (language: Language) =>
    !direct && visible.length < cards.length
      ? `${redact(text)}\n${t(language, "serverSlack.continueInDm")}`
      : redact(text);
  return { refs, redact, cards: visible, reply };
}

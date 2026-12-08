import { z } from "zod";
import { defineOp } from "../ops/define.ts";
import { date } from "../ops/fields.ts";
import { settings, timeOwner } from "./access.ts";
import { dayAt, timezone } from "./calendar.ts";
import { calculations, queryEntries } from "./entries.ts";
import { clientRef, getClient } from "./master.ts";
import { period } from "./workflow.ts";

const deDate = (day: string) =>
  new Intl.DateTimeFormat("de-DE", {
    timeZone: "UTC",
    day: "numeric",
    month: "numeric",
    year: "numeric",
  }).format(new Date(day));
/** Characters the brief keeps under, so a task body (800) has room for a file link. */
export const briefLimit = 600;

const hours = (seconds: number) =>
  new Intl.NumberFormat("de-DE", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(seconds / 3600);

/**
 * The read half of invoicing: what an invoice for one client needs, in one
 * call, so any agent can write it in any tool and then mark the entries with
 * `time.invoice`.
 */
const draft = defineOp({
  name: "time.invoice_draft",
  kind: "read",
  summary:
    "Gather everything an invoice for one client needs: billing address, period, positions by project with hours, rate and amount, totals, the proof-of-work export, what to call afterwards, and a short German brief.",
  positional: ["client"],
  input: z.strictObject({
    client: clientRef,
    from: date
      .optional()
      .describe("First day (default: the oldest open entry's day)."),
    to: date.optional().describe("Last day (default: today)."),
  }),
  async handler(ctx, { client: ref, from, to }) {
    await timeOwner(ctx);
    const config = await settings(ctx);
    const zone = timezone(ctx);
    const client = await getClient(ctx, ref);
    const today = dayAt(ctx.now, zone);
    const bounds = period(ctx, from ?? "2000-01-01", to ?? today);
    const rows = await queryEntries(ctx, {
      ...bounds,
      clients: [client.id],
      billable: true,
      invoiced: false,
      onlyFinished: true,
    });
    // Local days the open entries span, oldest first.
    const spanned = rows
      .flatMap((row) => [
        dayAt(Date.parse(row.entry.startedAt), zone),
        dayAt(Date.parse(row.entry.endedAt as string) - 1, zone),
      ])
      .sort();
    const first = spanned[0] ?? to ?? today;
    const last = spanned.at(-1) ?? first;
    const fromDay = from ?? first;
    const toDay = to ?? (rows.length ? last : today);
    const positions = new Map<
      string,
      {
        project: { slug: string; name: string } | null;
        rateCents: number | null;
        seconds: number;
        roundedSeconds: number;
        amountCents: number;
        entries: number;
      }
    >();
    for (const row of rows) {
      const figures = calculations(
        ctx,
        config,
        row,
        true,
        Math.max(bounds.start, Date.parse(row.entry.startedAt)),
        Math.min(bounds.end, Date.parse(row.entry.endedAt as string)),
      );
      const key = `${row.project?.slug ?? ""}:${row.entry.rateCents ?? "none"}`;
      const position = positions.get(key) ?? {
        project: row.project
          ? { slug: row.project.slug, name: row.project.name }
          : null,
        rateCents: row.entry.rateCents,
        seconds: 0,
        roundedSeconds: 0,
        amountCents: 0,
        entries: 0,
      };
      position.seconds += figures.seconds;
      position.roundedSeconds += figures.roundedSeconds;
      position.amountCents += figures.amountCents;
      position.entries += 1;
      positions.set(key, position);
    }
    const list = [...positions.values()].sort(
      (a, b) =>
        (a.project?.name ?? "").localeCompare(b.project?.name ?? "", "de") ||
        (b.rateCents ?? 0) - (a.rateCents ?? 0),
    );
    const totals = list.reduce(
      (sum, item) => ({
        roundedSeconds: sum.roundedSeconds + item.roundedSeconds,
        amountCents: sum.amountCents + item.amountCents,
      }),
      { roundedSeconds: 0, amountCents: 0 },
    );
    const missing = [
      ...(client.address?.trim() ? [] : ["address"]),
      ...new Set(
        list
          .filter((item) => item.rateCents === null)
          .map((item) => `rate:${item.project?.slug ?? "ohne-projekt"}`),
      ),
    ];
    const entryIds = rows.map((row) => row.entry.id);
    const money = (cents: number) =>
      new Intl.NumberFormat("de-DE", {
        style: "currency",
        currency: config.currency,
      }).format(cents / 100);
    const range = `${deDate(fromDay)} – ${deDate(toDay)}`;
    const exportInput = {
      kind: "leistungsnachweis" as const,
      format: "pdf" as const,
      ids: entryIds.slice(0, 500),
    };
    const invoiceInput =
      entryIds.length <= 500
        ? { ref: "<Rechnungsnummer>", ids: entryIds }
        : {
            ref: "<Rechnungsnummer>",
            client: client.id,
            from: fromDay,
            to: toDay,
          };
    const title = `Rechnung für ${client.name} · ${range}`;
    // A task body holds 800 characters; the brief stays well under it so the
    // web can add the Leistungsnachweis link. Everything else is one
    // time.invoice_draft call away.
    const position = (item: (typeof list)[number]) =>
      `- ${item.project?.name ?? "Ohne Projekt"}: ${hours(item.roundedSeconds)} Std. × ${item.rateCents === null ? "Satz fehlt" : money(item.rateCents)} = ${money(item.amountCents)}`;
    const compose = (shown: number) =>
      [
        `Rechnung für **${client.name}** schreiben, Leistungszeitraum ${range}.`,
        `Adresse: ${client.address?.trim() ? client.address.trim().replace(/\n+/g, ", ") : "fehlt, bitte beim Owner nachfragen"}`,
        "",
        ...list.slice(0, shown).map(position),
        ...(list.length > shown
          ? [`- und ${list.length - shown} weitere Positionen`]
          : []),
        `Summe netto: ${hours(totals.roundedSeconds)} Std. = ${money(totals.amountCents)}`,
        "",
        `Leistungsnachweis anhängen. Danach die Rechnungsnummer mit \`time.invoice\` eintragen; alle Daten und die ${entryIds.length} \`entryIds\` liefert \`time.invoice_draft\` mit \`client\` "${client.id}".`,
      ].join("\n");
    let shown = Math.min(list.length, 4);
    let brief = compose(shown);
    while (Array.from(brief).length > briefLimit && shown > 0)
      brief = compose(--shown);
    return {
      client: {
        id: client.id,
        name: client.name,
        address: client.address ?? null,
      },
      sender: {
        name: config.companyName ?? null,
        address: config.companyAddress ?? null,
      },
      from: fromDay,
      to: toDay,
      currency: config.currency,
      positions: list.map((item) => ({
        project: item.project,
        rateCents: item.rateCents,
        hours: Math.round((item.roundedSeconds / 3600) * 100) / 100,
        seconds: item.seconds,
        roundedSeconds: item.roundedSeconds,
        amountCents: item.amountCents,
        entries: item.entries,
      })),
      totals,
      entryIds,
      missing,
      export: { op: "time.export" as const, input: exportInput },
      afterwards: { op: "time.invoice" as const, input: invoiceInput },
      title,
      brief,
    };
  },
});

export const invoiceOps = [draft] as const;

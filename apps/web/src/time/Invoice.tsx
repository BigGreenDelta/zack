import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { errorText, op, opQuery } from "../lib/api";
import { useActors, useProjects } from "../shell/data";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { FieldMessage, Input } from "../ui/Input";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { useTimeWrite } from "./actions";
import { dayLabel, decimal, money } from "./model";
import { useDownload } from "./Report";

/**
 * One client's invoice, ready: the positions as the invoice will show them,
 * what is missing (asked right here, once), and three ways out — hand it to
 * an agent, take the Leistungsnachweis, or enter the invoice number.
 */
export function Invoice({ client }: { client: string }) {
  const draft = useQuery(opQuery("time.invoice_draft", { client })).data;
  const projects = useProjects();
  const actors = useActors();
  const download = useDownload();
  const { write, busy } = useTimeWrite();
  const [ref, setRef] = useState("");
  const [message, setMessage] = useState("");
  const [handing, setHanding] = useState(false);
  const refId = useId();
  if (!draft) return <p className="px-1 text-meta text-text-2">…</p>;
  if (!draft.entryIds.length)
    return (
      <p className="px-1 text-meta text-text-2">
        Für {draft.client.name} ist alles abgerechnet.
      </p>
    );
  const agents = actors.agents.filter((agent) => !agent.disabledAt);
  const missingRates = draft.missing
    .filter((item) => item.startsWith("rate:"))
    .map((item) => item.slice(5));
  async function handOff(agent: string) {
    if (!draft) return;
    setHanding(true);
    setMessage("");
    try {
      const file = await op("time.export", {
        ...draft.export.input,
        showAmounts: true,
      });
      const task = await op("task.create", {
        title: draft.title,
        body: `${draft.brief}\n\nLeistungsnachweis: [${file.name}](${file.path})`,
        assignee: agent,
        project: draft.positions.find((item) => item.project)?.project?.slug,
        confirmed: true,
      });
      toast.success(
        `Rechnung an ${actors.byHandle.get(agent)?.name ?? agent} gegeben · Z-${task.num}`,
      );
    } catch (error) {
      setMessage(errorText(error));
    } finally {
      setHanding(false);
    }
  }
  async function mark(event: FormEvent) {
    event.preventDefault();
    if (!draft || !ref.trim())
      return setMessage("Gib die Rechnungsnummer ein.");
    setMessage("");
    try {
      await write(
        "time.invoice",
        { ref: ref.trim(), ids: draft.entryIds },
        `${draft.client.name} · Rechnung ${ref.trim()} eingetragen`,
      );
      setRef("");
    } catch (error) {
      setMessage(errorText(error));
    }
  }
  const handButton = (
    <Button
      variant="primary"
      disabled={handing || !agents.length || draft.missing.length > 0}
      title={
        !agents.length
          ? "Verbinde zuerst einen Agenten unter Einstellungen"
          : draft.missing.length
            ? "Erst Adresse und Stundensatz ergänzen"
            : undefined
      }
      onClick={() => agents.length === 1 && void handOff(agents[0].handle)}
    >
      Rechnung an Agent geben
    </Button>
  );
  return (
    <section
      aria-label={`Rechnung für ${draft.client.name}`}
      className="glass-tile space-y-4 rounded-panel border border-line p-4 sm:p-5"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-title font-semibold">
          Rechnung für {draft.client.name}
        </h2>
        <p className="text-meta text-text-2">
          {dayLabel(draft.from)} – {dayLabel(draft.to)}
        </p>
      </div>
      <div className="space-y-1">
        {draft.positions.map((item) => (
          <div
            key={`${item.project?.slug}-${item.rateCents}`}
            className="flex flex-wrap items-baseline gap-x-3 text-body"
          >
            <span className="flex min-w-0 basis-full items-center gap-2 sm:flex-1 sm:basis-auto">
              <Bead
                hue={item.project ? projects.hue(item.project.slug) : undefined}
              />
              <span className="truncate">
                {item.project?.name ?? "Ohne Projekt"}
              </span>
            </span>
            <span className="font-mono text-meta tabular-nums text-text-2 max-sm:pl-4">
              {decimal(item.roundedSeconds)} Std. ×{" "}
              {item.rateCents === null ? (
                <span className="text-bernstein">Satz fehlt</span>
              ) : (
                money(item.rateCents, draft.currency)
              )}
            </span>
            <span className="ml-auto w-28 shrink-0 text-right font-mono tabular-nums">
              {money(item.amountCents, draft.currency)}
            </span>
          </div>
        ))}
        <div className="flex items-baseline gap-3 border-t border-line pt-2 text-body font-semibold">
          <span className="flex-1 whitespace-nowrap">Summe netto</span>
          <span className="font-mono text-meta tabular-nums text-text-2">
            {decimal(draft.totals.roundedSeconds)} Std.
          </span>
          <span className="w-28 shrink-0 text-right font-mono tabular-nums">
            {money(draft.totals.amountCents, draft.currency)}
          </span>
        </div>
      </div>
      {draft.missing.includes("address") && (
        <Address client={draft.client.id} name={draft.client.name} />
      )}
      {missingRates.map((slug) => (
        <Rate
          key={slug}
          slug={slug}
          from={draft.from}
          to={draft.to}
          name={projects.bySlug.get(slug)?.name ?? slug}
        />
      ))}
      <div className="flex flex-wrap items-center justify-end gap-2">
        <Button
          variant="ghost"
          onClick={() =>
            void download.prepare({
              ...draft.export.input,
              showAmounts: true,
            })
          }
        >
          Leistungsnachweis
        </Button>
        {agents.length > 1 && !draft.missing.length ? (
          <Menu
            label="Rechnung an Agent geben"
            trigger={handButton}
            items={agents.map((agent) => ({
              label: agent.name,
              onSelect: () => void handOff(agent.handle),
            }))}
          />
        ) : (
          handButton
        )}
      </div>
      <form
        onSubmit={(event) => void mark(event)}
        className="flex flex-wrap items-center gap-2 border-t border-line pt-3"
      >
        <label htmlFor={refId} className="text-meta text-text-2">
          Rechnung geschrieben?
        </label>
        <Input
          id={refId}
          value={ref}
          placeholder="Rechnungsnummer"
          onChange={(event) => setRef(event.target.value)}
          className="max-w-[200px]"
        />
        <Button type="submit" variant="secondary" disabled={busy}>
          Als abgerechnet markieren
        </Button>
      </form>
      <FieldMessage>{message}</FieldMessage>
    </section>
  );
}

function Address({ client, name }: { client: string; name: string }) {
  const { write, busy } = useTimeWrite();
  const [text, setText] = useState("");
  const id = useId();
  return (
    <form
      className="space-y-2 rounded-card border border-dashed border-bernstein/60 p-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!text.trim()) return;
        void write(
          "client.update",
          { client, address: text.trim() },
          "Rechnungsadresse gespeichert",
        ).catch((error) => toast.error(errorText(error)));
      }}
    >
      <label htmlFor={id} className="block text-meta text-bernstein">
        Rechnungsadresse für {name} fehlt
      </label>
      <textarea
        id={id}
        rows={3}
        value={text}
        placeholder={"Straße und Nummer\nPLZ Ort"}
        onChange={(event) => setText(event.target.value)}
        className="well w-full rounded-control px-3 py-2 text-body"
      />
      <div className="flex justify-end">
        <Button type="submit" size="sm" variant="secondary" disabled={busy}>
          Speichern
        </Button>
      </div>
    </form>
  );
}

function Rate({
  slug,
  name,
  from,
  to,
}: {
  slug: string;
  name: string;
  from: string;
  to: string;
}) {
  const { write, busy } = useTimeWrite();
  const [text, setText] = useState("");
  const id = useId();
  return (
    <form
      className="flex flex-wrap items-center gap-2 rounded-card border border-dashed border-bernstein/60 p-3"
      onSubmit={(event) => {
        event.preventDefault();
        const cents = Math.round(Number(text.replace(",", ".")) * 100);
        if (!Number.isFinite(cents) || cents <= 0) return;
        // The rate goes on the project; open entries take it at once.
        void write(
          "project.update",
          { slug, hourlyRateCents: cents },
          "Stundensatz gespeichert",
        )
          .then(() =>
            write(
              "time.rerate",
              { from, to, project: slug },
              "Offene Einträge neu bewertet",
            ),
          )
          .catch((error) => toast.error(errorText(error)));
      }}
    >
      <label htmlFor={id} className="flex-1 text-meta text-bernstein">
        Stundensatz für {name} fehlt
      </label>
      <Input
        id={id}
        inputMode="decimal"
        value={text}
        placeholder="95,00"
        onChange={(event) => setText(event.target.value)}
        className="max-w-[120px]"
      />
      <Button type="submit" size="sm" variant="secondary" disabled={busy}>
        Speichern
      </Button>
    </form>
  );
}

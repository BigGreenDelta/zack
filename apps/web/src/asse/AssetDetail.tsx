import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import { useState } from "react";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { statusLabel, taskId } from "../tasks/model";
import { Button } from "../ui/Button";
import { Sheet, SheetClose } from "../ui/Dialog";
import { Input, Textarea } from "../ui/Input";
import { IconChevron, IconClose, IconLink, IconPlus } from "../ui/icons";
import { StaticDoc } from "../wiki/editor/useWikiEditor";
import { ConnectDialog, ConnectionList } from "./Connections";
import {
  type AssetDetail,
  assetState,
  category,
  formatDay,
  formString,
  number,
  type Portfolio,
  refFor,
  stateByKind,
  usePortfolioWrite,
} from "./model";
import {
  AgentMark,
  AssetLabel,
  Field,
  Heading,
  Rating,
  Select,
  Sparkline,
} from "./Parts";
import { RoutineSection } from "./Routines";
import { WinCapture, WinCard } from "./Wins";

type DetailProps = {
  id?: string;
  close: () => void;
  open: (id: string) => void;
  map?: Portfolio;
  openTask: (num: number) => void;
};
export function AssetDetailSheet({ id, close, ...props }: DetailProps) {
  const query = useQuery({
    ...opQuery("asset.get", { id: id ?? "" }),
    enabled: !!id,
  });
  return (
    <Sheet
      open={!!id}
      onOpenChange={(value) => !value && close()}
      title="Ass im Detail"
      scope="modal"
    >
      <div className="asse-sheet">
        {id &&
          (query.data ? (
            <Detail
              key={query.data.id}
              asset={query.data}
              close={close}
              {...props}
            />
          ) : (
            <div className="asse-sheet-bar">
              <span>
                {query.isError
                  ? "Das Ass konnte nicht geladen werden. Lade die Seite neu."
                  : "Ass wird geladen …"}
              </span>
              <Close />
            </div>
          ))}
      </div>
    </Sheet>
  );
}

function Close() {
  return (
    <SheetClose aria-label="Schließen" className="asse-close">
      <IconClose size={18} />
    </SheetClose>
  );
}

function Detail({
  asset,
  close,
  open,
  map,
  openTask,
}: Omit<DetailProps, "id"> & { asset: AssetDetail }) {
  const [editing, setEditing] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [capturing, setCapturing] = useState(false);
  const ownRef = refFor(asset.id);
  return (
    <>
      <header className="asse-sheet-bar">
        <AssetLabel asset={asset} />
        {asset.agentWritten && <AgentMark />}
        {asset.archivedAt && <span className="asse-pill">Archiviert</span>}
        <div className="ml-auto flex items-center gap-1">
          {!editing && !asset.archivedAt && (
            <Button variant="ghost" size="sm" onClick={() => setEditing(true)}>
              Bearbeiten
            </Button>
          )}
          <Close />
        </div>
      </header>
      <div className="asse-sheet-scroll">
        <h2 className="asse-sheet-title text-lit">{asset.title}</h2>
        {asset.summary && <p className="asse-sheet-summary">{asset.summary}</p>}
        {editing ? (
          <AssetForm
            asset={asset}
            close={() => setEditing(false)}
            archived={close}
          />
        ) : (
          <>
            <div className="asse-detail-ratings glass-tile">
              {(
                [
                  ["Wert", "value"],
                  ["Aufwand", "effort"],
                  ["Sicherheit", "confidence"],
                ] as const
              ).map(([label, key]) => (
                <div key={key}>
                  <span>{label}</span>
                  <strong>
                    {asset[key]}
                    <small> / 5</small>
                  </strong>
                  <Rating label={label} value={asset[key]} />
                </div>
              ))}
            </div>
            {!!asset.tags.length && (
              <ul className="asse-tags">
                {[...new Set(asset.tags)].map((tag) => (
                  <li key={tag}>{tag}</li>
                ))}
              </ul>
            )}
            {(asset.relationship ||
              asset.useFor ||
              asset.lastContact ||
              asset.expectedEffect) && (
              <dl className="asse-facts">
                {asset.relationship && (
                  <div>
                    <dt>Woher wir uns kennen</dt>
                    <dd>{asset.relationship}</dd>
                  </div>
                )}
                {asset.useFor && (
                  <div>
                    <dt>Wofür</dt>
                    <dd>{asset.useFor}</dd>
                  </div>
                )}
                {asset.lastContact && (
                  <div>
                    <dt>Zuletzt gesprochen</dt>
                    <dd>{formatDay(asset.lastContact)}</dd>
                  </div>
                )}
                {asset.expectedEffect && (
                  <div>
                    <dt>Erwarteter Effekt</dt>
                    <dd>{asset.expectedEffect}</dd>
                  </div>
                )}
              </dl>
            )}
            {asset.notes && (
              <section>
                <Heading>Notizen</Heading>
                <div className="asse-notes">
                  <StaticDoc markdown={asset.notes} />
                </div>
              </section>
            )}
            {asset.kind === "produkt" && <Metrics asset={asset} />}
            <section>
              <Heading
                action={
                  !asset.archivedAt && (
                    <Button
                      size="sm"
                      icon={<IconLink size={14} />}
                      onClick={() => setConnecting(true)}
                    >
                      Verbinden mit …
                    </Button>
                  )
                }
              >
                Verbindungen
              </Heading>
              {asset.links.length ? (
                <ConnectionList
                  map={map}
                  edges={asset.links}
                  only={ownRef}
                  open={open}
                />
              ) : (
                <p className="asse-notice">
                  Zeig, welche Leute, Produkte oder Projekte zusammengehören.
                </p>
              )}
            </section>
            <section>
              <Heading
                action={
                  !asset.archivedAt && (
                    <Button
                      size="sm"
                      icon={<IconPlus size={14} />}
                      onClick={() => setCapturing(true)}
                    >
                      Festhalten
                    </Button>
                  )
                }
              >
                Erfolge
              </Heading>
              {asset.wins.length ? (
                <div className="asse-routine-stack">
                  {asset.wins.map((win) => (
                    <WinCard key={win.id} win={win} />
                  ))}
                </div>
              ) : (
                <p className="asse-notice">
                  Halte einen konkreten Erfolg für dieses Ass fest.
                </p>
              )}
            </section>
            {asset.kind === "hebel" && !asset.archivedAt && (
              <RoutineSection assetId={asset.id} openTask={openTask} />
            )}
            {asset.project && (
              <section>
                <Heading
                  action={
                    <Link
                      className="asse-text-link"
                      to="/projekte/$slug"
                      params={{ slug: asset.project.slug }}
                    >
                      Zum Projekt <IconChevron size={13} />
                    </Link>
                  }
                >
                  Offene Aufgaben
                </Heading>
                {asset.openTasks.length ? (
                  <ul className="asse-open-tasks">
                    {asset.openTasks.map((task) => (
                      <li key={task.num}>
                        <button
                          type="button"
                          onClick={() => openTask(task.num)}
                        >
                          <span>{task.title}</span>
                          <small>
                            {taskId(task.num)} · {statusLabel[task.status]}
                          </small>
                          <IconChevron size={14} />
                        </button>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="asse-notice">
                    In {asset.project.name} ist gerade nichts offen.
                  </p>
                )}
              </section>
            )}
          </>
        )}
      </div>
      {connecting && (
        <ConnectDialog
          fixed
          nodes={map?.nodes ?? []}
          initial={{ from: ownRef }}
          close={() => setConnecting(false)}
        />
      )}
      {capturing && (
        <WinCapture open of={ownRef} close={() => setCapturing(false)} />
      )}
    </>
  );
}

function AssetForm({
  asset,
  close,
  archived,
}: {
  asset: AssetDetail;
  close: () => void;
  archived: () => void;
}) {
  const { list: projects } = useProjects();
  const { write, busy } = usePortfolioWrite();
  return (
    <form
      className="asse-form"
      onSubmit={async (event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const input = {
          id: asset.id,
          title: formString(data, "title"),
          summary: formString(data, "summary"),
          notes: formString(data, "notes"),
          tags: formString(data, "tags")
            .split(",")
            .map((tag) => tag.trim())
            .filter(Boolean),
          value: Number(data.get("value")),
          effort: Number(data.get("effort")),
          confidence: Number(data.get("confidence")),
          ...(asset.kind === "produkt"
            ? { project: formString(data, "project") || null }
            : {}),
          ...(asset.kind === "kontakt"
            ? {
                relationship: formString(data, "relationship") || null,
                useFor: formString(data, "useFor") || null,
                lastContact: formString(data, "lastContact") || null,
              }
            : {
                status: formString(data, "status") as NonNullable<
                  AssetDetail["status"]
                >,
              }),
          ...(asset.kind === "hebel"
            ? { expectedEffect: formString(data, "expectedEffect") || null }
            : {}),
        };
        if (await write("asset.update", input, "Änderungen gespeichert."))
          close();
      }}
    >
      <Field label="Name">
        <Input
          required
          name="title"
          defaultValue={asset.title}
          maxLength={fieldLimits.assetTitle}
        />
      </Field>
      <Field label="Kurzbeschreibung">
        <Input
          name="summary"
          defaultValue={asset.summary}
          maxLength={fieldLimits.assetSummary}
        />
      </Field>
      {asset.kind !== "kontakt" && (
        <Field label="Zustand">
          <Select name="status" defaultValue={asset.status ?? ""} required>
            {stateByKind[asset.kind].map((state) => (
              <option key={state} value={state}>
                {assetState[state]}
              </option>
            ))}
          </Select>
        </Field>
      )}
      {asset.kind === "produkt" && (
        <Field label="Projekt">
          <Select name="project" defaultValue={asset.project?.slug ?? ""}>
            <option value="">Ohne Projekt</option>
            {projects.map(({ slug, name }) => (
              <option key={slug} value={slug}>
                {name}
              </option>
            ))}
          </Select>
        </Field>
      )}
      {asset.kind === "kontakt" && (
        <>
          <Field label="Woher kennt ihr euch?">
            <Textarea
              name="relationship"
              defaultValue={asset.relationship ?? ""}
              maxLength={fieldLimits.assetLine}
            />
          </Field>
          <Field label="Wofür?">
            <Textarea
              name="useFor"
              defaultValue={asset.useFor ?? ""}
              maxLength={fieldLimits.assetLine}
            />
          </Field>
          <Field label="Zuletzt gesprochen">
            <Input
              type="date"
              name="lastContact"
              defaultValue={asset.lastContact ?? ""}
            />
          </Field>
        </>
      )}
      {asset.kind === "hebel" && (
        <Field label="Erwarteter Effekt">
          <Textarea
            name="expectedEffect"
            defaultValue={asset.expectedEffect ?? ""}
            maxLength={fieldLimits.assetLine}
          />
        </Field>
      )}
      <div className="asse-form-ratings">
        {(
          [
            ["Wert", "value"],
            ["Aufwand", "effort"],
            ["Sicherheit", "confidence"],
          ] as const
        ).map(([label, name]) => (
          <Field key={name} label={label}>
            <Select name={name} defaultValue={asset[name]}>
              {[1, 2, 3, 4, 5].map((score) => (
                <option key={score} value={score}>
                  {score} / 5
                </option>
              ))}
            </Select>
          </Field>
        ))}
      </div>
      <Field label="Tags, durch Kommas getrennt">
        <Input name="tags" defaultValue={asset.tags.join(", ")} />
      </Field>
      <Field label="Notizen (Markdown)">
        <Textarea
          name="notes"
          defaultValue={asset.notes}
          maxLength={fieldLimits.assetNotes}
        />
      </Field>
      <div className="asse-form-actions">
        <Button
          variant="ghost"
          className="mr-auto text-glut"
          disabled={busy}
          onClick={async () => {
            if (
              await write(
                "asset.archive",
                { id: asset.id },
                `${category[asset.kind]} archiviert.`,
              )
            )
              archived();
          }}
        >
          Archivieren
        </Button>
        <Button variant="ghost" onClick={close}>
          Abbrechen
        </Button>
        <Button variant="primary" type="submit" disabled={busy}>
          Speichern
        </Button>
      </div>
    </form>
  );
}

function Metrics({ asset }: { asset: AssetDetail }) {
  const [adding, setAdding] = useState(false);
  const { busy, write } = usePortfolioWrite();
  const groups = new Map<string, AssetDetail["metrics"]>();
  for (const metric of asset.metrics) {
    const group = groups.get(metric.label);
    if (group) group.push(metric);
    else groups.set(metric.label, [metric]);
  }
  return (
    <section>
      <Heading
        action={
          !asset.archivedAt &&
          !adding && (
            <Button
              size="sm"
              icon={<IconPlus size={14} />}
              onClick={() => setAdding(true)}
            >
              Zahl eintragen
            </Button>
          )
        }
      >
        Kennzahlen
      </Heading>
      {adding && (
        <form
          className="asse-form asse-routine-form glass-tile"
          onSubmit={async (event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            if (
              await write(
                "asset.metric",
                {
                  id: asset.id,
                  label: formString(data, "label"),
                  value: Number(data.get("value")),
                  at: formString(data, "date") || undefined,
                },
                "Zahl eingetragen.",
              )
            )
              setAdding(false);
          }}
        >
          <Field label="Kennzahl">
            <Input
              name="label"
              required
              maxLength={fieldLimits.metricLabel}
              list="asse-metric-labels"
              placeholder="z. B. Zahlende Kunden"
            />
          </Field>
          <datalist id="asse-metric-labels">
            {[...groups.keys()].map((label) => (
              <option key={label} value={label} />
            ))}
          </datalist>
          <div className="asse-form-grid">
            <Field label="Wert">
              <Input type="number" step="any" name="value" required />
            </Field>
            <Field label="Datum">
              <Input type="date" name="date" />
            </Field>
          </div>
          <div className="asse-form-actions">
            <Button variant="ghost" onClick={() => setAdding(false)}>
              Abbrechen
            </Button>
            <Button variant="primary" type="submit" disabled={busy}>
              Eintragen
            </Button>
          </div>
        </form>
      )}
      {!asset.metrics.length && !adding && (
        <p className="asse-notice">
          Trag eine Zahl ein, die du im Verlauf sehen willst.
        </p>
      )}
      <div className="asse-routine-stack">
        {[...groups].map(([label, readings]) => (
          <details className="asse-metric glass-tile" key={label}>
            <summary>
              <span>
                <small>{label}</small>
                <strong>{number.format(readings[0].value)}</strong>
              </span>
              <Sparkline
                values={readings
                  .slice(0, 30)
                  .reverse()
                  .map(({ value }) => value)}
              />
            </summary>
            <ul>
              {readings.map((row) => (
                <li key={row.id}>
                  <time dateTime={row.at}>{formatDay(row.at)}</time>
                  <strong>{number.format(row.value)}</strong>
                  {row.agentWritten && <AgentMark />}
                </li>
              ))}
            </ul>
          </details>
        ))}
      </div>
    </section>
  );
}

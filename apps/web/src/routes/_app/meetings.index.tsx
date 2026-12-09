import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import type { OpInput, OpOutput } from "@zack/core";
import { type FormEvent, type ReactNode, useId, useState } from "react";
import { errorText, op, opQuery } from "../../lib/api";
import { providerName, Section, Tile, when } from "../../meetings/parts";
import { setupSteps } from "../../meetings/setup";
import { useMe } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { cx } from "../../ui/cx";
import { FieldMessage, Input, Textarea } from "../../ui/Input";
import { toast } from "../../ui/Toast";

const statusQuery = opQuery("meeting.status", {});
const listQuery = opQuery("meeting.list", { limit: 12 });

export const Route = createFileRoute("/_app/meetings/")({
  loader: ({ context }) =>
    Promise.all([
      context.queryClient.query(statusQuery),
      context.queryClient.query(listQuery),
    ]),
  head: () => ({ meta: [{ title: "Meetings · Zack" }] }),
  component: MeetingsPage,
});

type Status = OpOutput<"meeting.status">;
type Platform = Status["platforms"][number];

const jobName: Record<string, string> = {
  "meeting.extract": "Meeting zusammenfassen, Aufgaben finden und abgleichen",
};

const stateLabel: Record<string, string> = {
  waiting: "wartet auf Text",
  asking: "Rückfrage",
  processing: "wird gelesen",
  agent: "beim Agent",
  ready: "fertig",
  skipped: "übersprungen",
  empty: "ohne Text",
};

/** The one sentence about a platform: what is wrong, or when the last meeting came. */
function sentence(platform: Platform) {
  if (platform.problem) return platform.problem;
  if (!platform.connected) return "Nicht verbunden.";
  if (!platform.lastMeetingAt)
    return "Verbunden. Noch kein Meeting angekommen.";
  return `Verbunden. Zuletzt angekommen: ${when(platform.lastMeetingAt)} · ${platform.meetings} Meetings.`;
}

function useRefresh() {
  const client = useQueryClient();
  return () =>
    Promise.all([
      client.invalidateQueries({ queryKey: statusQuery.queryKey }),
      client.invalidateQueries({ queryKey: ["op", "meeting.list"] }),
    ]);
}

/** `/meetings`: what is connected, the rules, whether the model runs, recent meetings. */
function MeetingsPage() {
  const me = useMe();
  const owner = me.role === "owner";
  const { data: status } = useQuery(statusQuery);
  const { data: meetings = [] } = useQuery(listQuery);
  if (!status) return null;
  const google = status.platforms.find(
    (platform) => platform.provider === "google",
  );
  const slack = status.platforms.find(
    (platform) => platform.provider === "slack",
  );
  return (
    <PageColumn>
      <PageHeader
        title="Meetings"
        meta="Google Meet und Slack-Huddles kommen von selbst an. Ein Meeting gehört einer Person, meist der, die es angesetzt hat: Nur sie sieht es, bis sie es teilt, und was sie annimmt, sieht das Team."
      />
      <div className="flex flex-col gap-10">
        <Section id="sources" title="Verbunden">
          {google && <GoogleTile platform={google} owner={owner} />}
          {slack && <SlackTile platform={slack} owner={owner} />}
        </Section>
        <Rules status={status} owner={owner} />
        <Model status={status} />
        <Section
          id="recent"
          title="Letzte Meetings"
          hint="Eins-zu-eins-Meetings siehst nur du und die andere Person."
        >
          <Tile className="px-2 py-1.5">
            {meetings.length ? (
              <ul className="flex flex-col">
                {meetings.map((meeting) => (
                  <RecentRow key={meeting.id} meeting={meeting} />
                ))}
              </ul>
            ) : (
              <p className="px-2 py-2 text-body text-text-3">
                Noch keine Meetings.
              </p>
            )}
          </Tile>
        </Section>
      </div>
    </PageColumn>
  );
}

function PlatformHead({ platform }: { platform: Platform }) {
  return (
    <div className="flex min-w-0 items-start gap-3">
      <span
        aria-hidden="true"
        className={cx(
          "mt-[7px] size-2.5 shrink-0 rounded-full",
          platform.problem
            ? "bg-bernstein"
            : platform.connected
              ? "bg-minze"
              : "bg-fill-3",
        )}
      />
      <div className="min-w-0 flex-1">
        <h3 className="text-body font-semibold text-text">
          {providerName[platform.provider]}
        </h3>
        <p
          className={cx(
            "text-meta",
            platform.problem ? "text-bernstein" : "text-text-2",
          )}
        >
          {sentence(platform)}
        </p>
        {platform.account && (
          <p className="truncate text-meta text-text-3">
            Admin: {platform.account}
          </p>
        )}
      </div>
    </div>
  );
}

function GoogleTile({
  platform,
  owner,
}: {
  platform: Platform;
  owner: boolean;
}) {
  const refresh = useRefresh();
  const [open, setOpen] = useState(false);
  const [admin, setAdmin] = useState("");
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const adminId = useId();
  const keyId = useId();
  const errorId = useId();
  const connect = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await op("meeting.connect", {
        provider: "google",
        admin: admin.trim(),
        serviceAccountKey: key,
      });
      setKey("");
      setOpen(false);
      await refresh();
      toast("Google Workspace verbunden.");
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Tile className="flex flex-col gap-3">
      <PlatformHead platform={platform} />
      {owner && !open && (
        <div className="flex flex-wrap gap-2">
          <Button
            variant={platform.connected ? "secondary" : "primary"}
            onClick={() => setOpen(true)}
          >
            {platform.connected ? "Schlüssel ersetzen" : "Verbinden"}
          </Button>
          {platform.connected && (
            <>
              <Button
                variant="ghost"
                onClick={async () => {
                  await op("meeting.sync", {}).catch((failure) =>
                    toast(errorText(failure)),
                  );
                  await refresh();
                }}
              >
                Jetzt abrufen
              </Button>
              <Button
                variant="ghost"
                onClick={async () => {
                  await op("meeting.disconnect", { provider: "google" });
                  await refresh();
                  toast("Getrennt. Der Schlüssel ist gelöscht.");
                }}
              >
                Trennen
              </Button>
            </>
          )}
        </div>
      )}
      {open && (
        <form onSubmit={connect} className="flex flex-col gap-3">
          <ol className="list-decimal pl-5 text-meta text-text-2">
            {setupSteps("Google Workspace").map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
          <p className="text-meta text-text-2">
            Ein Agent mit Browser kann das übernehmen: gib ihm den Leitfaden{" "}
            <a
              className="underline decoration-text-3 underline-offset-2"
              href="/meetings-setup.md"
            >
              Meetings einrichten
            </a>
            .
          </p>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor={adminId}
              className="text-meta font-medium text-text-2"
            >
              E-Mail eines Workspace-Admins
            </label>
            <Input
              id={adminId}
              type="email"
              value={admin}
              autoComplete="off"
              onChange={(event) => setAdmin(event.target.value)}
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor={keyId}
              className="text-meta font-medium text-text-2"
            >
              Schlüsseldatei (JSON)
            </label>
            <Textarea
              id={keyId}
              rows={4}
              value={key}
              spellCheck={false}
              autoComplete="off"
              aria-describedby={error ? errorId : undefined}
              onChange={(event) => setKey(event.target.value)}
              className="font-mono text-[12.5px]"
              data-own-size
            />
            <p className="text-[12px] text-text-3">
              Wird verschlüsselt gespeichert und nie wieder angezeigt.
            </p>
            <FieldMessage id={errorId}>{error}</FieldMessage>
          </div>
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="ghost"
              onClick={() => setOpen(false)}
            >
              Abbrechen
            </Button>
            <Button
              type="submit"
              variant="primary"
              disabled={busy || !admin.trim() || !key.trim()}
            >
              {busy ? "Prüft …" : "Verbinden"}
            </Button>
          </div>
        </form>
      )}
    </Tile>
  );
}

function SlackTile({
  platform,
  owner,
}: {
  platform: Platform;
  owner: boolean;
}) {
  const refresh = useRefresh();
  const toggle = async () => {
    try {
      if (platform.connected)
        await op("meeting.disconnect", { provider: "slack" });
      else await op("meeting.connect", { provider: "slack" });
      await refresh();
    } catch (failure) {
      toast(errorText(failure));
    }
  };
  return (
    <Tile className="flex flex-col gap-3">
      <PlatformHead platform={platform} />
      {!platform.connected && (
        <p className="text-meta text-text-2">
          Liest die KI-Notizen von Huddles in Kanälen, in denen Zack ist.
          Notizen aus einem DM-Huddle teilst du mit Zack per DM.
        </p>
      )}
      {owner && (
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" onClick={toggle}>
            {platform.connected ? "Ausschalten" : "Einschalten"}
          </Button>
        </div>
      )}
    </Tile>
  );
}

function Rules({ status, owner }: { status: Status; owner: boolean }) {
  const refresh = useRefresh();
  const settings = status.settings;
  const save = async (input: OpInput<"meeting.settings">) => {
    try {
      await op("meeting.settings", input);
      await refresh();
      toast("Gespeichert.");
    } catch (failure) {
      toast(errorText(failure));
    }
  };
  const rule = [
    { value: "process", label: "Auswerten" },
    { value: "ask", label: "Erst fragen" },
    { value: "skip", label: "Überspringen" },
  ] as const;
  return (
    <Section
      id="rules"
      title="Regeln"
      hint={
        owner
          ? "Gilt für alle. Nur Owner können sie ändern."
          : "Gilt für alle. Owner können sie ändern."
      }
    >
      <Tile className="flex flex-col divide-y divide-line px-4 py-1">
        <Row label="Mit Externen" hint="Kunden oder Gäste waren dabei.">
          <Select
            label="Mit Externen"
            disabled={!owner}
            value={settings.externalRule}
            options={rule}
            onChange={(value) => save({ externalRule: value as "process" })}
          />
        </Row>
        <Row label="Privat markiert" hint="Im Kalender als privat markiert.">
          <Select
            label="Privat markiert"
            disabled={!owner}
            value={settings.privateRule}
            options={rule}
            onChange={(value) => save({ privateRule: value as "process" })}
          />
        </Row>
        <Row
          label="Transkripte behalten"
          hint="Danach löscht Zack den Rohtext; Aufgaben und Entscheidungen bleiben."
        >
          <Select
            label="Transkripte behalten"
            disabled={!owner}
            value={String(settings.transcriptDays)}
            options={[30, 90, 365].map((days) => ({
              value: String(days),
              label: `${days} Tage`,
            }))}
            onChange={(value) => save({ transcriptDays: Number(value) })}
          />
        </Row>
        <Row
          label="Briefing vorher"
          hint="Push vor Meetings, zu denen Zack etwas weiß."
        >
          <Select
            label="Briefing vorher"
            disabled={!owner}
            value={String(settings.briefingMinutes)}
            options={[0, 5, 10, 15, 30].map((minutes) => ({
              value: String(minutes),
              label: minutes ? `${minutes} Minuten` : "Aus",
            }))}
            onChange={(value) => save({ briefingMinutes: Number(value) })}
          />
        </Row>
      </Tile>
    </Section>
  );
}

function Model({ status }: { status: Status }) {
  const { model } = status;
  return (
    <Section
      id="model"
      title="KI"
      hint="Budget und Modell verwaltet Zack zentral für alle Hintergrund-Aufgaben. Ohne KI wertet ein verbundener Agent aus."
    >
      <Tile className="flex flex-col gap-2">
        <p
          className={cx(
            "text-body",
            model.problem ? "text-bernstein" : "text-text",
          )}
        >
          {model.problem ?? "Bereit: Meetings werden automatisch ausgewertet."}
        </p>
        <p className="text-meta text-text-2">
          Aufgabe: {model.jobs.map((job) => jobName[job] ?? job).join(", ")}
          {model.waitingForAgent > 0
            ? ` · ${model.waitingForAgent} warten auf einen Agent`
            : ""}
        </p>
      </Tile>
    </Section>
  );
}

function RecentRow({ meeting }: { meeting: OpOutput<"meeting.list">[number] }) {
  const refresh = useRefresh();
  const [confirm, setConfirm] = useState(false);
  // A departed person's meeting: listed for the workspace owner to delete,
  // never to read (no title, no link).
  const orphan = meeting.title === null;
  const meta = (
    <span className="block truncate text-meta text-text-2">
      {when(meeting.startedAt)} · {providerName[meeting.provider]}
      {meeting.project ? ` · ${meeting.project}` : ""}
      {meeting.shared && !orphan ? " · geteilt" : ""}
    </span>
  );
  return (
    <li className="flex min-w-0 items-center gap-2 px-2 py-2">
      {orphan ? (
        <span className="min-w-0 flex-1">
          <span className="block truncate text-body text-text-2">
            Privates Meeting einer Person, die nicht mehr dabei ist
          </span>
          {meta}
        </span>
      ) : (
        <Link
          to="/meetings/$id"
          params={{ id: meeting.id }}
          className="min-w-0 flex-1 rounded-control hover-fine:text-text"
        >
          <span className="block truncate text-body text-text">
            {meeting.title}
          </span>
          {meta}
        </Link>
      )}
      <Chip
        tone={
          meeting.state === "ready"
            ? "default"
            : meeting.state === "asking"
              ? "warn"
              : "draft"
        }
      >
        {stateLabel[meeting.state] ?? meeting.state}
      </Chip>
      {(meeting.yours || orphan) && (
        <Button
          variant={confirm ? "danger" : "ghost"}
          size="sm"
          onBlur={() => setConfirm(false)}
          onClick={async () => {
            if (!confirm) return setConfirm(true);
            try {
              await op("meeting.delete", { id: meeting.id });
              await refresh();
              toast(
                "Überall gelöscht: Text, Vorschläge und Karten. Angenommenes bleibt.",
              );
            } catch (failure) {
              toast(errorText(failure));
            }
          }}
        >
          {confirm ? "Wirklich löschen" : "Löschen"}
        </Button>
      )}
    </li>
  );
}

function Row({
  label,
  hint,
  children,
}: {
  label: string;
  hint: string;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-3">
      <div className="min-w-0 flex-1 basis-[200px]">
        <p className="text-body font-medium text-text">{label}</p>
        <p className="text-meta text-text-2">{hint}</p>
      </div>
      {children}
    </div>
  );
}

function Select({
  label,
  value,
  options,
  disabled,
  onChange,
}: {
  label: string;
  value: string;
  options: readonly { value: string; label: string }[];
  disabled?: boolean;
  onChange: (value: string) => void;
}) {
  return (
    <select
      aria-label={label}
      className="well select-field h-9 rounded-control pl-2.5 text-[13.5px] text-text outline-none disabled:opacity-70"
      value={value}
      disabled={disabled}
      onChange={(event) => onChange(event.target.value)}
    >
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
}

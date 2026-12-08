import { Link } from "@tanstack/react-router";
import { useMemo, useState } from "react";
import { useActors, useMe } from "../shell/data";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { Input } from "../ui/Input";
import {
  decisionReasonLabel,
  formatShortDate,
  type IdeaListItem,
  ideaId,
  stageLabel,
} from "./model";

type ArchiveFilter = "alle" | "meine" | "entschieden" | "geparkt" | "verworfen";
type SortCol = "num" | "stage" | "votes" | "wert" | "sicherheit" | "updatedAt";

export function ArchiveView({
  ideas,
  onNewIdea,
}: {
  ideas: IdeaListItem[];
  onNewIdea: () => void;
}) {
  const me = useMe();
  const actors = useActors();
  const [filter, setFilter] = useState<ArchiveFilter>("alle");
  const [query, setQuery] = useState("");
  const [sortCol, setSortCol] = useState<SortCol>("updatedAt");
  const [asc, setAsc] = useState(false);

  const toggleSort = (col: SortCol) => {
    if (sortCol === col) setAsc((v) => !v);
    else {
      setSortCol(col);
      setAsc(false);
    }
  };

  const rows = useMemo(() => {
    const q = query.trim().toLowerCase();
    const filtered = ideas.filter((item) => {
      if (filter === "meine" && item.owner !== me.handle) return false;
      if (
        filter === "entschieden" &&
        !["bauen", "geparkt", "verworfen"].includes(item.stage)
      )
        return false;
      if (filter === "geparkt" && item.stage !== "geparkt") return false;
      if (filter === "verworfen" && item.stage !== "verworfen") return false;
      if (!q) return true;
      const hay = [
        ideaId(item.num),
        item.title,
        item.summary,
        item.decisionReason ? decisionReasonLabel[item.decisionReason] : "",
        item.decisionLearning,
        item.revisitTrigger,
        item.tags.join(" "),
      ]
        .filter(Boolean)
        .join(" ")
        .toLowerCase();
      return hay.includes(q);
    });

    const dir = asc ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (sortCol) {
        case "num":
          return (a.num - b.num) * dir;
        case "stage":
          return a.stage.localeCompare(b.stage) * dir;
        case "votes":
          return (a.votes - b.votes) * dir;
        case "wert":
          return ((a.avgWert ?? 0) - (b.avgWert ?? 0)) * dir;
        case "sicherheit":
          return ((a.avgSicherheit ?? 0) - (b.avgSicherheit ?? 0)) * dir;
        default:
          return a.updatedAt.localeCompare(b.updatedAt) * dir;
      }
    });
  }, [ideas, filter, query, me.handle, sortCol, asc]);

  if (ideas.length === 0) {
    return (
      <EmptyState
        action={
          <Button variant="primary" onClick={onNewIdea}>
            Erste Idee festhalten
          </Button>
        }
      >
        Hier entsteht das Gedächtnis aller Ideen – inklusive Begründung, warum
        etwas geparkt oder verworfen wurde.
      </EmptyState>
    );
  }

  const stageTone = (stage: IdeaListItem["stage"]) => {
    if (stage === "bauen" || stage === "validierung") return "ok" as const;
    if (stage === "geparkt") return "warn" as const;
    if (stage === "verworfen") return "danger" as const;
    return "default" as const;
  };

  const sortArrow = (col: SortCol) =>
    sortCol === col ? (asc ? " ↑" : " ↓") : "";

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ["alle", "Alle"],
              ["meine", "Meine"],
              ["entschieden", "Entschieden"],
              ["geparkt", "Geparkt"],
              ["verworfen", "Verworfen"],
            ] as const
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              aria-pressed={filter === key}
              onClick={() => setFilter(key)}
              className={cx(
                "press h-8 rounded-full px-3 text-meta font-medium transition-colors",
                filter === key
                  ? "glass-lit text-text"
                  : "bg-fill-1 text-text-2 hover-fine:bg-fill-2 hover-fine:text-text",
              )}
            >
              {label}
            </button>
          ))}
        </div>
        <Input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Suchen (Titel, Grund, Erkenntnis) …"
          className="h-9 sm:w-[310px]"
        />
      </div>

      {rows.length === 0 ? (
        <EmptyState>Keine Ideen passen zu diesem Filter.</EmptyState>
      ) : (
        <>
          {/* Desktop dense sortable table */}
          <div className="glass-tile hidden overflow-x-auto rounded-[18px] md:block">
            <table className="w-full border-collapse text-left text-meta">
              <thead>
                <tr className="border-b border-line text-[12px] font-semibold text-text-3">
                  <th className="py-3 pr-2 pl-4">
                    <button
                      type="button"
                      onClick={() => toggleSort("num")}
                      className="hover-fine:text-text"
                    >
                      ID{sortArrow("num")}
                    </button>
                  </th>
                  <th className="px-3 py-3">Idee & Entscheidungsnotiz</th>
                  <th className="px-3 py-3">
                    <button
                      type="button"
                      onClick={() => toggleSort("stage")}
                      className="hover-fine:text-text"
                    >
                      Phase{sortArrow("stage")}
                    </button>
                  </th>
                  <th className="px-3 py-3">Belege</th>
                  <th className="px-3 py-3 text-right">
                    <button
                      type="button"
                      onClick={() => toggleSort("wert")}
                      className="hover-fine:text-text"
                    >
                      W / A / S{sortArrow("wert")}
                    </button>
                  </th>
                  <th className="px-3 py-3 text-right">
                    <button
                      type="button"
                      onClick={() => toggleSort("votes")}
                      className="hover-fine:text-text"
                    >
                      Stimmen{sortArrow("votes")}
                    </button>
                  </th>
                  <th className="py-3 pr-4 pl-3 text-right">
                    <button
                      type="button"
                      onClick={() => toggleSort("updatedAt")}
                      className="hover-fine:text-text"
                    >
                      Stand{sortArrow("updatedAt")}
                    </button>
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {rows.map((item) => {
                  const owner = item.owner
                    ? actors.byHandle.get(item.owner)
                    : null;
                  return (
                    <tr
                      key={item.id}
                      className="transition-colors hover-fine:bg-fill-1"
                    >
                      <td className="py-3 pr-2 pl-4 align-top font-mono text-[12px] whitespace-nowrap text-text-3">
                        {ideaId(item.num)}
                      </td>
                      <td className="max-w-[440px] px-3 py-3 align-top">
                        <Link
                          to="/ideen/$ref"
                          params={{ ref: ideaId(item.num) }}
                          className="font-semibold text-text hover-fine:underline"
                        >
                          {item.title}
                        </Link>
                        {item.decisionReason && (
                          <p className="mt-1 text-[12.5px] text-text-2">
                            <span className="font-medium text-text">
                              {decisionReasonLabel[item.decisionReason]}
                            </span>
                            {item.decisionLearning
                              ? ` · ${item.decisionLearning}`
                              : ""}
                          </p>
                        )}
                        {item.revisitTrigger && (
                          <p className="mt-0.5 text-[12px] text-bernstein">
                            Wieder ansehen: {item.revisitTrigger}
                            {item.revisitOn
                              ? ` (${formatShortDate(item.revisitOn)})`
                              : ""}
                          </p>
                        )}
                      </td>
                      <td className="px-3 py-3 align-top whitespace-nowrap">
                        <Chip
                          tone={stageTone(item.stage)}
                          className="h-6 px-2.5 text-[12px]"
                        >
                          {stageLabel[item.stage]}
                        </Chip>
                      </td>
                      <td className="px-3 py-3 align-top whitespace-nowrap">
                        {item.evidence.einsatz > 0 ? (
                          <span className="font-medium text-minze">
                            {item.evidence.einsatz} Einsatz
                          </span>
                        ) : (
                          <span className="text-text-3">0 Einsatz</span>
                        )}
                        {item.evidence.meinung > 0 && (
                          <span className="ml-1.5 text-[12px] text-text-3">
                            · {item.evidence.meinung} Meinung
                          </span>
                        )}
                      </td>
                      <td className="tabular px-3 py-3 text-right align-top font-mono text-[12.5px] whitespace-nowrap text-text-2">
                        {item.avgWert !== null
                          ? `${item.avgWert} / ${item.avgAufwand} / ${item.avgSicherheit}`
                          : "–"}
                      </td>
                      <td className="tabular px-3 py-3 text-right align-top font-mono text-[12.5px] text-text-2">
                        {item.votes}
                      </td>
                      <td className="py-3 pr-4 pl-3 text-right align-top whitespace-nowrap text-text-3">
                        <div className="flex items-center justify-end gap-2">
                          <span className="text-[12px]">
                            {formatShortDate(item.decidedAt ?? item.updatedAt)}
                          </span>
                          {owner && (
                            <Avatar
                              actor={owner}
                              size="xs"
                              me={owner.handle === me.handle}
                            />
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {/* Mobile clean card list */}
          <div className="flex flex-col gap-2.5 md:hidden">
            {rows.map((item) => (
              <Link
                key={item.id}
                to="/ideen/$ref"
                params={{ ref: ideaId(item.num) }}
                className="glass-tile flex flex-col gap-2 rounded-[16px] p-3.5"
              >
                <div className="flex items-center gap-2">
                  <span className="font-mono text-[12px] text-text-3">
                    {ideaId(item.num)}
                  </span>
                  <Chip
                    tone={stageTone(item.stage)}
                    className="h-5 px-2 text-[11.5px]"
                  >
                    {stageLabel[item.stage]}
                  </Chip>
                  <span className="ml-auto tabular font-mono text-[12px] text-text-3">
                    ▲ {item.votes}
                  </span>
                </div>
                <p className="text-body font-semibold text-text">
                  {item.title}
                </p>
                {item.decisionReason && (
                  <p className="text-meta text-text-2">
                    <strong className="font-medium text-text">
                      {decisionReasonLabel[item.decisionReason]}:
                    </strong>{" "}
                    {item.decisionLearning}
                  </p>
                )}
                {item.revisitTrigger && (
                  <p className="text-[12.5px] text-bernstein">
                    Wieder ansehen: {item.revisitTrigger}
                  </p>
                )}
                <div className="flex items-center gap-3 text-[12px] text-text-3">
                  <span
                    className={
                      item.evidence.einsatz > 0 ? "text-minze" : undefined
                    }
                  >
                    {item.evidence.einsatz} Einsatz · {item.evidence.meinung}{" "}
                    Meinung
                  </span>
                  {item.avgWert !== null && (
                    <span className="ml-auto tabular">
                      Wert {item.avgWert} · Aufwand {item.avgAufwand} ·
                      Sicherheit {item.avgSicherheit}
                    </span>
                  )}
                </div>
              </Link>
            ))}
          </div>
        </>
      )}
    </div>
  );
}

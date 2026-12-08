import { useQueryClient } from "@tanstack/react-query";
import type { OpInput, OpName, OpOutput } from "@zack/core";
import { useState } from "react";
import { useUndo } from "../history/undo";
import { ApiError, errorText, op, opWithEvents } from "../lib/api";
import { toast } from "../ui/Toast";

export type Asset = OpOutput<"asset.list">[number];
export type AssetKind = Asset["kind"];
export type AssetDetail = OpOutput<"asset.get">;
export type Win = OpOutput<"win.list">[number];
export type Routine = OpOutput<"routine.list">[number];
export type Portfolio = OpOutput<"asset.map">;
export type Node = Portfolio["nodes"][number];

export const category = {
  produkt: "Produkt",
  kontakt: "Kontakt",
  hebel: "Hebel",
};
export const categoryTab = {
  produkt: "produkte",
  kontakt: "kontakte",
  hebel: "hebel",
} as const;
export const nodeKind = { ...category, project: "Projekt", idea: "Idee" };
export const winKinds = {
  "zahlender-kunde": "Zahlender Kunde",
  lob: "Lob / Zitat",
  launch: "Launch",
  abschluss: "Abschluss",
  zahl: "Zahl",
  meilenstein: "Meilenstein",
};
export const assetState = {
  aktiv: "Aktiv",
  "läuft von selbst": "Läuft von selbst",
  geparkt: "Geparkt",
  eingestellt: "Eingestellt",
  idee: "Idee",
  läuft: "Läuft",
  automatisiert: "Automatisiert",
  beendet: "Beendet",
};
export const stateByKind = {
  produkt: ["aktiv", "läuft von selbst", "geparkt", "eingestellt"],
  kontakt: [],
  hebel: ["idee", "läuft", "automatisiert", "beendet"],
} as const;
export const number = new Intl.NumberFormat("de-DE", {
  maximumFractionDigits: 2,
});
const calendar = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "short",
  year: "numeric",
  timeZone: "Europe/Berlin",
});
export const formatDay = (at: string) => calendar.format(new Date(at));
export const weekdays = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
export const refFor = (id: string) => `asset:${id}`;
export const shortTitle = (title: string) =>
  title
    .split(/\s+/)
    .slice(0, 2)
    .map((part) => part[0])
    .join("")
    .toUpperCase();

export function formString(data: FormData, key: string) {
  return String(data.get(key) ?? "").trim();
}

function writeError(error: unknown) {
  if (error instanceof ApiError) {
    if (error.code === "conflict")
      return "Das hat sich geändert oder ist schon vorhanden.";
    if (error.code === "not_found") return "Diesen Eintrag gibt es nicht mehr.";
    if (error.code === "forbidden") return "Dafür fehlt dir die Berechtigung.";
    if (error.code === "validation" && !error.message.startsWith("Too long"))
      return "Prüf bitte die eingegebenen Werte.";
  }
  return errorText(error);
}

export function usePortfolioWrite() {
  const client = useQueryClient();
  const offerUndo = useUndo();
  const [busy, setBusy] = useState(false);
  async function write<N extends OpName>(
    name: N,
    input: OpInput<N>,
    undoText?: string,
  ) {
    if (busy) return null;
    setBusy(true);
    try {
      const { data, events } = await opWithEvents(name, input);
      await client.invalidateQueries({ queryKey: ["op"] });
      if (data && typeof data === "object" && "suggestionId" in data)
        toast("Als Vorschlag in der Inbox abgelegt.");
      if (undoText && events[0]) {
        const [id] = events;
        offerUndo(undoText, async () => {
          await op("history.revert", { id });
          await client.invalidateQueries({ queryKey: ["op"] });
        });
      }
      return data;
    } catch (error) {
      toast.error(writeError(error));
      return null;
    } finally {
      setBusy(false);
    }
  }
  return { write, busy };
}

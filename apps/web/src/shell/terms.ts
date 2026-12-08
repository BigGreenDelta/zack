import type { Side, Tier } from "../tasks/model";

/**
 * One line for every word Zack made up, shown where the word appears (a
 * tooltip, a quiet line under a heading). Short enough to read in passing;
 * this is not a manual.
 */
export const terms = {
  heute: "Deine Aufgaben für heute. Was gestern liegen blieb, bleibt stehen.",
  inbox: "Was dich braucht: neue Aufgaben für dich, Entwürfe, Fragen.",
  pinnwand: "Aufgaben, die noch niemand hat. Wer Zeit hat, nimmt sie.",
  backlog:
    "Deine Aufgaben für später. Ohne Termin landen sie nach 7 Tagen im Papierkorb, außer du verlängerst.",
  projekte: "Alle Aufgaben nach Firma, Produkten und Beratung geordnet.",
  alle: "Jede offene Aufgabe im Team, als Liste, Board, Tabelle oder Graph.",
  team: "Wer gerade woran arbeitet, Menschen und Agents.",
  wiki: "Wissen des Teams, für Menschen und Agents.",
  verlauf:
    "Jede Änderung, auch von Agents. Was sich zurücknehmen lässt, hat einen Pfeil zurück.",
  zeit: "Deine Arbeitszeit: Timer, Tag, Woche und Auswertung.",
  ideen:
    "Ideen festhalten, die riskanteste Annahme mit einem Experiment prüfen, dann bauen, parken oder verwerfen.",
  asse: "Was ihr schon habt: Produkte, Kontakte, Hebel und Erfolge, und wie sie zusammenhängen.",
  agents: "Agents verbinden: Prompt kopieren, Tokens, was sie zuletzt taten.",
  schluessel:
    "API-Schlüssel des Teams, verschlüsselt. Agents fragen danach, eine Person gibt frei.",
  fokus: "Woran ein Produkt gerade vor allem arbeitet: Sales oder Produkt.",
  stand:
    "Ein, zwei Sätze zum aktuellen Stand. Agents lesen ihn, bevor sie arbeiten.",
  gewicht:
    "Leicht kann ein Agent erledigen, schwer braucht einen Menschen, groß braucht die Freigabe des Inhabers.",
  entwurf:
    "Von einem Agent oder aus einem Transkript vorgeschlagen. Zählt erst, wenn ein Mensch freigibt.",
  verlaengern: "Hält die Aufgabe 7 weitere Tage im Backlog.",
  archiv:
    "Archivierte Projekte sind überall sonst ausgeblendet. Aufgaben und Verlauf bleiben erhalten.",
} as const;

/** The views of the Ideen page, one line each. */
export const ideaViewHint = {
  wand: "Jede Idee als Karte, neu festgehaltene zuerst (Funke).",
  pipeline: "Ideen nach Stufe: Funke, Auswahl, Validierung, Bauen.",
  matrix: "Wert gegen Aufwand, aus den Bewertungen des Teams.",
  experimente:
    "Laufende Tests einer Annahme. Zählt nur Einsatz (Geld, Termin, echte Daten), keine bloße Meinung.",
  archiv: "Geparkte und verworfene Ideen, mit Grund.",
  vorlagen: "Fertige Abläufe für Experimente; sie legen die Aufgaben an.",
} as const;

/** What each area of projects is for, next to every place it is chosen. */
export const tierHint: Record<Tier, string> = {
  firma: "Interne Arbeit: Organisation, Verwaltung, eigene Infrastruktur.",
  produkt: "Unsere eigenen Produkte, jedes mit Sales und Produkt.",
  beratung: "Kundenprojekte, die wir für andere umsetzen.",
};

export const sideHint: Record<Side, string> = {
  sales: "Verkauf und Marketing",
  produkt: "Entwicklung des Produkts",
};

/** Tooltip for each Asse tab: what that view shows. */
export const asseTabHint = {
  ueberblick:
    "Fortschritt der Produkte, neue Erfolge, starke Kontakte und laufende Routinen.",
  produkte:
    "Produkte und wiederverwendbare Bausteine mit Stand und letzter Messung.",
  kontakte:
    "Menschen und Firmen: woher ihr euch kennt und wobei sie helfen können.",
  hebel: "Wege zu Reichweite oder Umsatz, nach Wert und Aufwand.",
  erfolge: "Belege, dass etwas funktioniert: Kunden, Zusagen, Zahlen, Lob.",
} as const;

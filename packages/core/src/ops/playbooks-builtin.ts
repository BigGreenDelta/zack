import type { PgDatabase, PgQueryResultHKT } from "drizzle-orm/pg-core";
import type { PlaybookStep } from "../db/schema.ts";
import * as schema from "../db/schema.ts";

export type BuiltInPlaybook = {
  slug: string;
  name: string;
  whenToUse: string;
  hypothesisTemplate: string;
  metric: string;
  defaultThreshold: string;
  typicalDurationDays: number;
  durationLabel: string;
  steps: PlaybookStep[];
  notice: string | null;
};

/**
 * The nine built-in validation playbooks shipped with Zack.
 * Each playbook defines a concrete recipe that turns into real Zack tasks
 * when an experiment starts.
 */
export const builtInPlaybooks: readonly BuiltInPlaybook[] = [
  {
    slug: "grundausstattung",
    name: "Grundausstattung",
    whenToUse:
      "Wenn eine Idee eine echte Außenfläche braucht: Domain, Landingpage, Kontakt, Analyse, Warteliste und Rechtstexte.",
    hypothesisTemplate:
      "Mindestens 100 % der Basisseite inklusive Preis, Warteliste und Rechtstexten sind innerhalb von 2 Tagen live.",
    metric: "Vollständige Checkliste und funktionierender Double-Opt-in-Test",
    defaultThreshold: "Alle 6 Bausteine live und Ende-zu-Ende getestet",
    typicalDurationDays: 3,
    durationLabel: "2–3 Tage",
    notice: null,
    steps: [
      {
        title: "Domain-Vorschläge prüfen und freie .de/.com-Optionen listen",
        body: "5–8 kurze, aussprechbare Domains prüfen, Markenkonflikte grob abklopfen und Favoriten markieren.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title: "Domain kaufen und DNS auf die Zielseite schalten",
        body: "Favorisierte Domain registrieren und DNS-Einträge inklusive TLS aktivieren.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 1,
      },
      {
        title: "Landingpage mit klarer Headline, Preis und einem CTA bauen",
        body: "Nutzenversprechen, konkreten Preis und genau eine Handlungsaufforderung umsetzen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 1,
      },
      {
        title: "Kontaktadresse und cookiefreie Analyse einrichten",
        body: "E-Mail-Weiterleitung einrichten und datenschutzfreundliche Seitenmessung ohne Cookie-Banner einbinden.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 1,
      },
      {
        title: "Warteliste mit Double-Opt-in anschließen",
        body: "Anmeldeformular mit Bestätigungsmail einrichten und einmal selbst komplett durchtesten.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 2,
      },
      {
        title: "Impressum und Datenschutzerklärung aus Firmenvorlagen einfügen",
        body: "Standard-Rechtstexte einsetzen, Kontaktdaten prüfen und auf der Seite verlinken.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 2,
      },
      {
        title: "Texte, Preis und Rechtstexte final freigeben",
        body: "Headline, Preisangabe, CTA und Pflichtangaben gegenlesen und für den Test freigeben.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 2,
      },
    ],
  },
  {
    slug: "markt-wettbewerbscheck",
    name: "Markt- und Wettbewerbscheck",
    whenToUse:
      "Ganz am Anfang einer Idee, bevor Zeit in Gespräche, Seiten oder Prototypen fließt.",
    hypothesisTemplate:
      "Mindestens 5 zahlende Lösungen oder Workarounds zeigen klaren Bedarf und mindestens einen wiederkehrenden Schmerzpunkt in Bewertungen.",
    metric:
      "Anzahl belegter Wettbewerber mit Preisen und wiederkehrenden Beschwerden",
    defaultThreshold:
      "Belege für bestehende Ausgaben oder Zeitaufwand plus mindestens ein scharfer ungelöster Schmerzpunkt",
    typicalDurationDays: 1,
    durationLabel: "2–4 Stunden",
    notice: null,
    steps: [
      {
        title: "5–10 Wettbewerber und Workarounds mit Preisen erfassen",
        body: "Direkte Tools, Excel-Workarounds und Dienstleister samt Preismodell als Belege festhalten.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title: "Wiederkehrende Beschwerden in Reviews und Foren sammeln",
        body: "Negative Bewertungen (G2, OMR, Foren, App-Stores) nach konkreten Schmerzpunkten auswerten.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title:
          "Suchnachfrage und offensichtliche Rechts- oder Plattformhürden prüfen",
        body: "Typische Suchbegriffe, regulatorische Auflagen (DSGVO, Branchenrecht) und API-Abhängigkeiten prüfen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title: "15-Minuten-Review: Keil und riskanteste Annahme benennen",
        body: "Recherche durchgehen, unseren schärfsten Einstiegspunkt formulieren und die riskanteste Annahme festlegen.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 1,
      },
    ],
  },
  {
    slug: "bekannte-fragen",
    name: "Bekannte fragen",
    whenToUse:
      "Um schnell herauszufinden, ob die Zielgruppe das Problem im Alltag wirklich hat und schon Zeit oder Geld investiert.",
    hypothesisTemplate:
      "Mindestens 6 von 10 passenden Kontakten schildern ein wiederkehrendes Problem mit Workaround und mindestens 3 machen einen konkreten nächsten Schritt fest.",
    metric: "Anteil bestätigter Problemfälle und konkreter Zusagen (Einsatz)",
    defaultThreshold:
      "Mindestens 6 von 10 mit wiederkehrendem Problem/Workaround und mindestens 3 echte Zusagen",
    typicalDurationDays: 7,
    durationLabel: "5–10 Tage",
    notice: null,
    steps: [
      {
        title: "20 passende Kontakte aus dem eigenen Netzwerk zusammenstellen",
        body: "Personen auflisten, die das Problem selbst haben – keine höflichen Freunde außerhalb der Zielgruppe.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 0,
      },
      {
        title: "Kurzen Gesprächsleitfaden ohne Pitch vorbereiten",
        body: "5 Fragen zum letzten konkreten Vorfall: Was ist passiert? Wie wurde es gelöst? Was hat es gekostet?",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title: "8–10 kurze Gespräche führen (nicht pitchen)",
        body: "15 Minuten zuhören, wie sie das Problem zuletzt gelöst haben. Am Ende um einen konkreten nächsten Schritt bitten.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 5,
      },
      {
        title: "Jedes Gespräch als Beleg mit Stärke erfassen und auswerten",
        body: "Klare Trennung zwischen netter Meinung und echtem Einsatz (Termin, Daten, Intro, Pilot-Zusage).",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 7,
      },
    ],
  },
  {
    slug: "landingpage-test",
    name: "Landingpage-Test",
    whenToUse:
      "Wenn das Problem verstanden ist und geprüft werden soll, ob Fremde beim echten Preis aktiv reagieren.",
    hypothesisTemplate:
      "Mindestens 5 % von 250 gezielten Kalt-Besuchern (15 % warm) bestätigen die Anmeldung und mindestens 20 % antworten auf die persönliche Rückfrage.",
    metric: "Double-Opt-in-Anmelderate und Antwortrate auf 24h-Rückfrage",
    defaultThreshold:
      "Mindestens 5 % bestätigte Anmeldungen (kalt) bzw. 15 % (warm) und >= 20 % Antworten",
    typicalDurationDays: 10,
    durationLabel: "7–14 Tage",
    notice: null,
    steps: [
      {
        title: "Hypothese, Preisanker und Zielgruppe vorab festschreiben",
        body: "Sichtbaren Preis und genau einen Call-to-Action festlegen, bevor die Seite gebaut wird.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 0,
      },
      {
        title: "Grundausstattung für die Test-Landingpage aufsetzen",
        body: "Domain, Seite mit Preis, Double-Opt-in-Warteliste, cookiefreie Messung und Rechtstexte live stellen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 2,
      },
      {
        title: "Mindestens 250 gezielte Besucher auf die Seite bringen",
        body: "Über passende Kanäle (Suchanzeigen, Fachgruppen, Netzwerk) gezielten Traffic steuern.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 7,
      },
      {
        title:
          "Jeder bestätigten Anmeldung innerhalb von 24 Stunden persönlich schreiben",
        body: "Eine kurze Frage zum konkreten Auslöser stellen und Antworten als Belege (Einsatz) festhalten.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 9,
      },
      {
        title: "Besucher, Bestätigungen und Antworten gegen Schwelle auswerten",
        body: "Zahlen als Beleg eintragen und Experiment abschließen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 10,
      },
    ],
  },
  {
    slug: "anzeigen-preistest",
    name: "Anzeigen- und Preistest",
    whenToUse:
      "Um Zahlungsbereitschaft und verschiedene Botschaften mit festem kleinem Budget messbar zu vergleichen.",
    hypothesisTemplate:
      "Mindestens 3,5 % CTR bei Suchanzeigen (0,45 % LinkedIn), mindestens 3 % klicken auf „Pilot anfragen“ am echten Preis und 20 % füllen die 3 Fragen aus.",
    metric: "Anzeigen-CTR, Preis-CTA-Klickrate und ausgefüllte 3-Fragen-Quote",
    defaultThreshold:
      "Suche CTR >= 3,5 % (LinkedIn >= 0,45 %), CTA >= 3 %, Fragen >= 20 %",
    typicalDurationDays: 10,
    durationLabel: "7–14 Tage",
    notice: null,
    steps: [
      {
        title: "2–3 Anzeigen-Winkel und festes Testbudget festlegen",
        body: "Unterschiedliche Schmerzpunkte formulieren und ein hartes Budgetlimit vorab definieren.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title:
          "Preisseite mit „Pilot anfragen“, ehrlicher Auflösung und 3 Fragen bauen",
        body: "Nach Klick auf den echten Preis offen sagen, dass wir im Pilotaufbau sind, und 3 kurze Fragen stellen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 2,
      },
      {
        title: "Kampagne mit Budgetdeckel starten und Tracking prüfen",
        body: "Anzeigen live schalten, Klicks und Ereignisse sauber verifizieren.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 3,
      },
      {
        title:
          "Kampagne nach Ablauf stoppen und Kennzahlen als Belege eintragen",
        body: "CTR, CTA-Rate und Antworten je Winkel vergleichen und Ergebnis bewerten.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 10,
      },
    ],
  },
  {
    slug: "email-outreach",
    name: "E-Mail-Outreach",
    whenToUse:
      "Für präzise Ansprache von Kontakten mit Einwilligung, Bestandskunden, warmem Netzwerk oder zulässigen Märkten.",
    hypothesisTemplate:
      "Mindestens 5 % der angeschriebenen Kontakte antworten positiv auf unsere kurze Klartext-Mail.",
    metric: "Anteil positiver Antworten je Versandwelle",
    defaultThreshold: "Mindestens 5 % positive Antworten",
    typicalDurationDays: 12,
    durationLabel: "10–14 Tage",
    notice:
      "Hinweis: In Deutschland ist Werbe-E-Mail ohne vorherige Einwilligung unzulässig, auch im B2B (UWG § 7); Direktnachrichten auf LinkedIn oder XING gelten ebenso. Nutze diese Vorlage nur für Personen mit Einwilligung, Bestandskunden, dein warmes Netzwerk oder Märkte, in denen es zulässig ist. Allgemeine Information, keine Rechtsberatung.",
    steps: [
      {
        title:
          "Kleine, präzise Empfängerliste mit zulässiger Grundlage zusammenstellen",
        body: "25–60 Kontakte (Einwilligung, Bestandskunden, warmes Netzwerk oder zulässiger Markt) sauber prüfen.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 0,
      },
      {
        title:
          "Eine kurze Klartext-Mail mit genau einer Frage und zwei Follow-ups entwerfen",
        body: "Kein HTML-Newsletter, kein Pitch-Roman – ein konkreter Anlass und eine leicht beantwortbare Frage.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 1,
      },
      {
        title: "Erstversand freigeben und abschicken",
        body: "Nachricht prüfen, persönlich versenden und Versandzeitpunkt festhalten.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 2,
      },
      {
        title: "Zwei Follow-ups im Abstand von 3–4 Tagen senden",
        body: "Kurz nachfassen bei allen, die noch nicht geantwortet haben.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 8,
      },
      {
        title: "Antworten kategorisieren und als Belege dokumentieren",
        body: "Positive Rückmeldungen, Einwände und gebuchte Termine mit Stärke erfassen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 12,
      },
    ],
  },
  {
    slug: "cold-calling-b2b",
    name: "Cold Calling (B2B)",
    whenToUse:
      "Um im B2B innerhalb weniger Tage direktes, ungefiltertes Feedback von Entscheidern zu bekommen.",
    hypothesisTemplate:
      "Mindestens 10 echte Gespräche und 3 gebuchte Folgetermine je 100–150 Wählversuche.",
    metric: "Echte Gespräche und gebuchte Folgetermine je 100–150 Anrufe",
    defaultThreshold:
      "Mindestens 10 echte Gespräche und 3 gebuchte Folgetermine je 100–150 Wählversuche",
    typicalDurationDays: 4,
    durationLabel: "3–5 Tage",
    notice:
      "Hinweis: Anrufe bei Verbrauchern erfordern eine Einwilligung; Anrufe im B2B erfordern einen konkreten, dokumentierten Anlass für ein mutmaßliches Interesse (UWG § 7). Allgemeine Information, keine Rechtsberatung.",
    steps: [
      {
        title: "50–100 Zielunternehmen mit dokumentiertem Anlass recherchieren",
        body: "Für jedes Unternehmen konkret notieren, warum gerade dort ein mutmaßliches Interesse besteht.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title: "Problem-first-Opener und Einwand-Notizen vorbereiten",
        body: "Kurzer Gesprächseinstieg über das konkrete Problem statt Produktpitch.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title:
          "2–3 fokussierte Anrufblöcke durchführen und jedes Gespräch loggen",
        body: "Feste 90-Minuten-Blöcke telefonieren; Ergebnis, Zitat und Folgeschritt direkt notieren.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 3,
      },
      {
        title: "Gesprächszahlen und Folgetermine als Belege auswerten",
        body: "Wählversuche, echte Gespräche und gebuchte Termine gegen die Schwelle legen.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 4,
      },
    ],
  },
  {
    slug: "prototyp-48h",
    name: "Prototyp in 48 Stunden",
    whenToUse:
      "Wenn die Nachfrage belegt ist oder eine riskante technische Machbarkeitsfrage im Mittelpunkt steht.",
    hypothesisTemplate:
      "Der Prototyp läuft innerhalb von 48 Stunden und mindestens 2 von 5 Live-Demos führen zu bezahltem Pilot, unterschriebenem LOI oder echten Kundendaten.",
    metric:
      "Machbarkeit in der Zeitbox und verbindliche Zusagen nach Live-Demos",
    defaultThreshold:
      "Läuft in 48 h und >= 2 von 5 Demos führen zu bezahltem Pilot, LOI oder echten Daten",
    typicalDurationDays: 5,
    durationLabel: "3–5 Tage (max. 2 Tage Code)",
    notice: null,
    steps: [
      {
        title: "Genau einen Screen oder das riskanteste Technikstück abgrenzen",
        body: "Alles weglassen, was nicht direkt die Kernannahme testet (kein Auth, kein Billing, kein Feinschliff).",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 0,
      },
      {
        title: "Prototyp innerhalb der 48-Stunden-Zeitbox bauen",
        body: "Fokussierte Umsetzung mit Agent-Unterstützung; nach 48 Stunden harter Baustopp.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 2,
      },
      {
        title: "Live-Demos mit 5–8 passenden Personen durchführen",
        body: "Echt durchspielen statt Folien zeigen und jede Demo mit einer konkreten Bitte beenden.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 4,
      },
      {
        title: "Demo-Zusagen und technische Befunde als Belege festhalten",
        body: "Trennen zwischen Lob (Meinung) und echtem Einsatz (Pilot, LOI, echte Daten).",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 5,
      },
    ],
  },
  {
    slug: "vorverkauf-pilot",
    name: "Vorverkauf / Pilot",
    whenToUse:
      "Der härteste Test vor dem vollen Produktbau: zahlen echte Kunden und nutzen sie die Lösung wiederholt?",
    hypothesisTemplate:
      "Mindestens 3 zahlende Pilotkunden nutzen die Lösung aktiv über zwei Runden und wollen zum vollen Preis weitermachen.",
    metric: "Zahlende Pilotkunden mit Nutzung über zwei Runden",
    defaultThreshold:
      "Mindestens 3 zahlende Kunden, die es über zwei Runden aktiv nutzen",
    typicalDurationDays: 21,
    durationLabel: "2–4 Wochen",
    notice: null,
    steps: [
      {
        title:
          "Einseitiges Pilotangebot mit klarem Preis und Lieferumfang schreiben",
        body: "Leistung, Laufzeit, Preis und Erfolgskriterium auf eine Seite bringen.",
        weight: "easy",
        defaultAssignee: "agent",
        dayOffset: 0,
      },
      {
        title: "3–5 Pilotkunden verbindlich abschließen",
        body: "Angebot vorlegen und schriftliche Zusage oder Anzahlung einsammeln (Beleg: Einsatz).",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 5,
      },
      {
        title: "Runde 1 von Hand oder mit Skripten liefern",
        body: "Ergebnis sauber ausliefern und tatsächliche Nutzung sowie Reibungspunkte protokollieren.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 12,
      },
      {
        title: "Runde 2 liefern und nach Verlängerung zum vollen Preis fragen",
        body: "Nach der zweiten Nutzung aktiv um Fortsetzung zum regulären Preis bitten.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 19,
      },
      {
        title: "Pilot-Zahlen als Belege sichern und Bau-Entscheidung treffen",
        body: "Zahlende Kunden, Wiedernutzung und Weiterführung festhalten und Idee entscheiden.",
        weight: "hard",
        defaultAssignee: "owner",
        dayOffset: 21,
      },
    ],
  },
];

/**
 * Installs the nine built-in validation playbooks idempotently right after
 * database migrations run. Read operations never write playbooks.
 */
export async function installBuiltInPlaybooks(
  db: PgDatabase<PgQueryResultHKT, typeof schema>,
) {
  await db
    .insert(schema.playbook)
    .values(
      builtInPlaybooks.map((item) => ({
        slug: item.slug,
        name: item.name,
        whenToUse: item.whenToUse,
        hypothesisTemplate: item.hypothesisTemplate,
        metric: item.metric,
        defaultThreshold: item.defaultThreshold,
        typicalDurationDays: item.typicalDurationDays,
        durationLabel: item.durationLabel,
        steps: item.steps,
        notice: item.notice,
        builtIn: true,
      })),
    )
    .onConflictDoNothing({ target: schema.playbook.slug });
}

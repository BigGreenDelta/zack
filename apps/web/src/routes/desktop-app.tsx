import { createFileRoute, Link } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { useState, useSyncExternalStore } from "react";
import { desktopRelease } from "../server/desktop-downloads.server";
import { Button, ButtonLink } from "../ui/Button";

const getDesktopRelease = createServerFn({ method: "GET" }).handler(() =>
  desktopRelease(),
);

export const Route = createFileRoute("/desktop-app")({
  loader: () => getDesktopRelease(),
  head: () => ({ meta: [{ title: "Desktop-App · Zack" }] }),
  component: Downloads,
});

const platforms = {
  "macos-universal": "macOS (Apple-Chip und Intel)",
  "linux-x64": "Linux (64 Bit)",
  "windows-x64": "Windows (64 Bit, experimentell)",
};
type Platform = keyof typeof platforms;

function browserPlatform(): Platform | null {
  const agent = navigator.userAgent;
  if (/Android|iPhone|iPad|iPod/i.test(agent)) return null;
  if (/Macintosh/i.test(agent) && navigator.maxTouchPoints < 2)
    return "macos-universal";
  if (/Windows/i.test(agent) && !/ARM/i.test(agent)) return "windows-x64";
  if (/Linux.*x86_64/i.test(agent)) return "linux-x64";
  return null;
}

function noPlatform() {
  return null;
}

function subscribePlatform() {
  return () => {};
}

function Downloads() {
  const release = Route.useLoaderData();
  const detected = useSyncExternalStore(
    subscribePlatform,
    browserPlatform,
    noPlatform,
  );
  const preferred = detected ?? "macos-universal";
  const [copyStatus, setCopyStatus] = useState("");
  const primary = release?.platforms[preferred];
  const mac = release?.platforms["macos-universal"];
  const installer =
    release?.origin && `curl -fsSL ${release.origin}/install-app.sh | sh`;
  const otherBuilds = (Object.keys(platforms) as Platform[])
    .filter((platform) => !primary || platform !== preferred)
    .flatMap((platform) => {
      const file = release?.platforms[platform];
      return file ? [{ platform, ...file }] : [];
    });

  return (
    <main className="mx-auto flex min-h-dvh max-w-[660px] flex-col gap-5 px-4 py-10 sm:px-8">
      <Link to="/" className="self-start text-meta text-text-2 hover:underline">
        ← Zurück zu Zack
      </Link>
      <h1 className="text-panel font-medium">Desktop-App</h1>
      {release && (primary || otherBuilds.length) ? (
        <>
          <p className="text-meta text-text-2">
            Version {release.version} ·{" "}
            {new Intl.DateTimeFormat("de-DE", {
              dateStyle: "long",
              timeZone: "UTC",
            }).format(new Date(release.date))}
          </p>
          {mac &&
            installer &&
            (preferred === "macos-universal" || !detected) && (
              <section className="flex flex-col gap-2 rounded-card border border-line p-4">
                <h2 className="font-medium">Empfohlen auf dem Mac</h2>
                <p className="text-meta text-text-2">
                  Kopiere den Befehl, füge ihn im Terminal ein und drücke die
                  Eingabetaste. Zack wird geprüft, installiert und geöffnet.
                </p>
                <code className="break-all font-mono text-meta">
                  {installer}
                </code>
                <div className="flex flex-wrap items-center gap-2">
                  <Button
                    onClick={async () => {
                      try {
                        await navigator.clipboard.writeText(installer);
                        setCopyStatus("Befehl kopiert.");
                      } catch {
                        setCopyStatus("Markiere den Befehl und kopiere ihn.");
                      }
                    }}
                  >
                    Befehl kopieren
                  </Button>
                  <span role="status" className="text-meta text-text-2">
                    {copyStatus}
                  </span>
                </div>
              </section>
            )}
          {primary && (
            <ButtonLink
              href={primary.url}
              size="lg"
              variant="primary"
              className="self-start"
            >
              Für {platforms[preferred]} herunterladen
            </ButtonLink>
          )}
          {otherBuilds.length > 0 && (
            <div className="flex flex-wrap gap-2">
              {otherBuilds.map(({ platform, url }) => (
                <ButtonLink key={platform} href={url}>
                  {platforms[platform]}
                </ButtonLink>
              ))}
            </div>
          )}
          {mac && (
            <details
              className="text-meta text-text-2"
              open={preferred === "macos-universal" || undefined}
            >
              <summary className="cursor-pointer">
                Mac-Download einmalig freigeben
              </summary>
              <p className="mt-2">
                Entpacke die ZIP-Datei, ziehe Zack in „Programme“ und versuche,
                die App zu öffnen. Gehe zu „Systemeinstellungen“ → „Datenschutz
                &amp; Sicherheit“, scrolle nach unten und klicke auf „Dennoch
                öffnen“ („Open Anyway“). Bestätige im Dialog mit „Öffnen“.
              </p>
              {detected && preferred !== "macos-universal" && installer && (
                <code className="mt-2 block break-all font-mono">
                  {installer}
                </code>
              )}
            </details>
          )}
          {preferred === "linux-x64" && primary && (
            <p className="text-meta text-text-2">
              Entpacke das Archiv und starte <code>zack-desktop</code>.
            </p>
          )}
        </>
      ) : (
        <p className="text-text-2">
          Es wurde noch keine Desktop-Version veröffentlicht.
        </p>
      )}
    </main>
  );
}

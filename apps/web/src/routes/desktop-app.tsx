import { createFileRoute, Link } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { type ReactNode, useState, useSyncExternalStore } from "react";
import { desktopRelease } from "../server/desktop-downloads.server";
import { Button, ButtonLink } from "../ui/Button";
import { IconCheck, IconCopy, IconDownload } from "../ui/icons";

const getDesktopRelease = createServerFn({ method: "GET" }).handler(() =>
  desktopRelease(),
);

export const Route = createFileRoute("/desktop-app")({
  loader: () => getDesktopRelease(),
  head: () => ({ meta: [{ title: "Desktop-App · Zack" }] }),
  component: Downloads,
});

const platforms = {
  "macos-universal": {
    name: "macOS",
    detail: "Apple-Chip und Intel",
    archive: "ZIP",
  },
  "windows-x64": { name: "Windows", detail: "64 Bit", archive: "ZIP" },
  "linux-x64": { name: "Linux", detail: "64 Bit", archive: "tar.gz" },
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

const releaseDate = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "long",
  timeZone: "UTC",
});

const megabytes = (bytes: number) =>
  `${Math.max(1, Math.round(bytes / 1_000_000))} MB`;

const macCommand = (origin: string) =>
  `curl -fsSL ${origin}/install-app.sh | sh`;

const installers = {
  "macos-universal": {
    title: "Auf dem Mac installieren",
    shell: "im Terminal",
    prompt: "$",
    command: macCommand,
  },
  "windows-x64": {
    title: "Unter Windows installieren",
    shell: "in PowerShell",
    prompt: ">",
    command: (origin: string) => `irm '${origin}/install-app.ps1' | iex`,
  },
  "linux-x64": null,
};

/** A shell command in a well; the prompt sign is decoration and not selectable. */
function Command({ prompt, children }: { prompt: string; children: string }) {
  return (
    <div className="well flex gap-2.5 rounded-[16px] px-4 py-3.5 font-mono text-meta leading-[21px]">
      <span aria-hidden="true" className="text-text-3 select-none">
        {prompt}
      </span>
      <code className="min-w-0 break-all text-text select-all">{children}</code>
    </div>
  );
}

/** The install command with its copy button: the primary action where one exists. */
function InstallerCommand({
  shell,
  prompt,
  command,
}: {
  shell: string;
  prompt: string;
  command: string;
}) {
  const [copied, setCopied] = useState<boolean | null>(null);
  return (
    <>
      <p className="mt-1.5 text-body text-text-2">
        Kopiere den Befehl, füge ihn {shell} ein und drücke die Eingabetaste.
        Zack wird geprüft, installiert und geöffnet.
      </p>
      <div className="mt-5">
        <Command prompt={prompt}>{command}</Command>
      </div>
      <Button
        variant="primary"
        size="lg"
        wide
        className="mt-3"
        icon={copied ? <IconCheck size={18} /> : <IconCopy size={18} />}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(command);
            setCopied(true);
          } catch {
            setCopied(false);
          }
        }}
      >
        {copied ? "Befehl kopiert" : "Befehl kopieren"}
      </Button>
      <p
        role="status"
        className={copied === false ? "mt-2 text-meta text-text-2" : "sr-only"}
      >
        {copied === false
          ? "Markiere den Befehl und kopiere ihn."
          : copied && "Befehl kopiert."}
      </p>
    </>
  );
}

function MacDownloadHelp({
  preferred,
  command,
}: {
  preferred: boolean;
  command?: string;
}) {
  return (
    <details className="group text-meta text-text-2">
      <summary className="-mx-2 flex w-fit cursor-pointer list-none items-center gap-1.5 rounded-full px-2 py-1 outline-none hover-fine:text-text focus-visible:outline-solid [&::-webkit-details-marker]:hidden">
        <svg
          aria-hidden="true"
          viewBox="0 0 16 16"
          className="size-3 fill-none stroke-current stroke-[1.8] transition-transform duration-150 group-open:rotate-90"
        >
          <path d="m6 4 4 4-4 4" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
        Mac-Download einmalig freigeben
      </summary>
      <p className="mt-1.5 pl-[18px]">
        Entpacke die ZIP-Datei, ziehe Zack in „Programme“ und versuche, die App
        zu öffnen. Gehe zu „Systemeinstellungen“ → „Datenschutz und Sicherheit“,
        scrolle nach unten und klicke auf „Dennoch öffnen“ („Open Anyway“).
        Bestätige im Dialog mit „Öffnen“.
      </p>
      {!preferred && command && (
        <div className="mt-3 pl-[18px]">
          <Command prompt="$">{command}</Command>
        </div>
      )}
    </details>
  );
}

function ArchiveHelp({ platform }: { platform: Platform }) {
  if (platform === "macos-universal") return null;
  const executable = platform === "windows-x64" ? "Zack.exe" : "zack-desktop";
  return (
    <p className="text-meta text-text-2">
      Entpacke das Archiv und starte{" "}
      <code className="font-mono text-text">{executable}</code>.
    </p>
  );
}

function Divider({ children }: { children: ReactNode }) {
  return (
    <div className="my-5 flex items-center gap-3 text-meta text-text-3">
      <span className="h-px flex-1 bg-line" />
      {children}
      <span className="h-px flex-1 bg-line" />
    </div>
  );
}

function Downloads() {
  const release = Route.useLoaderData();
  const detected = useSyncExternalStore(
    subscribePlatform,
    browserPlatform,
    noPlatform,
  );
  const preferred = detected ?? "macos-universal";
  const primary = detected ? release?.platforms[detected] : undefined;
  const mac = release?.platforms["macos-universal"];
  const origin = release?.origin;
  const installer = primary && origin ? installers[preferred] : null;
  const otherBuilds = (Object.keys(platforms) as Platform[])
    .filter((platform) => !primary || platform !== preferred)
    .flatMap((platform) => {
      const file = release?.platforms[platform];
      return file ? [{ platform, ...file }] : [];
    });
  const { name, detail, archive } = platforms[preferred];
  const macHelp = mac && (
    <MacDownloadHelp
      preferred={Boolean(primary && preferred === "macos-universal")}
      command={origin && macCommand(origin)}
    />
  );

  return (
    <main className="relative flex min-h-dvh flex-col items-center overflow-hidden px-4 pt-[calc(var(--safe-top)+16px)] pb-[calc(var(--safe-bottom)+40px)]">
      {/* Chrome needs darkness around it: a soft shade behind icon and sheet. */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 bg-[radial-gradient(64%_70%_at_50%_44%,rgb(3_4_12/0.7),transparent_76%)]"
      />
      <Link
        to="/"
        className="press relative -ml-1 flex h-9 items-center self-start rounded-full px-3.5 text-meta font-medium text-text-2 outline-none hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid sm:ml-2"
      >
        ← Zurück zu Zack
      </Link>

      <div className="relative my-auto flex w-full max-w-[560px] flex-col pt-7 pb-4">
        <header className="flex items-center gap-7 self-center max-sm:gap-5">
          <div className="relative size-[124px] shrink-0 max-sm:size-[92px]">
            {/* The icon lights the glass around it. */}
            <img
              aria-hidden="true"
              alt=""
              src="/brand/app-icon.webp"
              className="absolute inset-0 size-full translate-y-5 scale-[1.2] opacity-75 blur-[34px] saturate-150"
            />
            <img
              alt=""
              src="/brand/app-icon.webp"
              width={124}
              height={124}
              className="relative size-full drop-shadow-[0_16px_26px_rgb(0_0_10/0.6)]"
            />
          </div>
          <div className="min-w-0">
            <img
              alt="Zack"
              src="/brand/wordmark-chrome.webp"
              width={256}
              height={60}
              className="h-[60px] w-auto max-sm:h-[46px]"
            />
            <h1 className="mt-3.5 text-[26px] leading-[30px] font-semibold tracking-[-0.025em] max-sm:mt-2.5 max-sm:text-[22px] max-sm:leading-[26px]">
              Desktop-App
            </h1>
          </div>
        </header>
        {/* Phones cannot be told apart from an unknown computer; say it once. */}
        <p className="mt-5 text-center text-meta text-text-2 sm:hidden">
          Für Mac, Windows und Linux. Öffne diese Seite an deinem Rechner.
        </p>

        {release && (primary || otherBuilds.length) ? (
          <>
            {primary && (
              <section
                aria-labelledby="download-primary"
                className="glass-sheet rim relative mt-8 flex w-full flex-col rounded-[30px] p-8 max-sm:mt-7 max-sm:p-6"
              >
                <p className="mb-1.5 flex items-center gap-2 text-meta font-medium text-text-2">
                  {detected && (
                    <span className="size-2 rounded-full bg-strom shadow-[0_0_10px_var(--color-strom)]" />
                  )}
                  {detected && "Dein System · "}
                  {name}, {detail}
                </p>
                <h2
                  id="download-primary"
                  className="text-panel font-semibold tracking-[-0.02em]"
                >
                  {installer ? installer.title : `Zack für ${name}`}
                </h2>
                <p className="tabular mt-1 text-meta text-text-2">
                  Version {primary.version} ·{" "}
                  {releaseDate.format(new Date(primary.date))}
                </p>
                {installer && origin ? (
                  <>
                    <InstallerCommand
                      shell={installer.shell}
                      prompt={installer.prompt}
                      command={installer.command(origin)}
                    />
                    <Divider>oder als Archiv</Divider>
                    <ButtonLink href={primary.url} size="lg">
                      <IconDownload size={18} />
                      {archive} herunterladen
                      <span className="tabular font-medium text-text-2">
                        {megabytes(primary.size)}
                      </span>
                    </ButtonLink>
                  </>
                ) : (
                  <ButtonLink
                    href={primary.url}
                    size="lg"
                    variant="primary"
                    className="mt-5"
                  >
                    <IconDownload size={18} />
                    Für {name} herunterladen
                    <span className="tabular font-medium opacity-70">
                      {megabytes(primary.size)}
                    </span>
                  </ButtonLink>
                )}
                <div className="mt-4 empty:hidden">
                  {preferred === "macos-universal" ? (
                    macHelp
                  ) : (
                    <ArchiveHelp platform={preferred} />
                  )}
                </div>
              </section>
            )}

            {otherBuilds.length > 0 && (
              <section
                aria-labelledby="download-others"
                className="mt-7 w-full"
              >
                <h2
                  id="download-others"
                  className="px-1 pb-2.5 text-eyebrow font-semibold text-text-2"
                >
                  {primary ? "Andere Systeme" : "Downloads"}
                </h2>
                <ul className="grid gap-2.5 sm:grid-cols-2">
                  {otherBuilds.map(({ platform, url, size, version, date }) => (
                    <li key={platform}>
                      <a
                        href={url}
                        className="glass-tile press flex items-center gap-3 rounded-[18px] py-3.5 pr-4 pl-[18px] outline-none transition-[background-color] duration-150 hover-fine:bg-[rgb(40_46_78/0.5)] focus-visible:outline-solid"
                      >
                        <span className="min-w-0 flex-1">
                          <span className="block text-title font-semibold">
                            {platforms[platform].name}
                          </span>
                          <span className="tabular block text-meta text-text-2">
                            {platforms[platform].detail} · {megabytes(size)}
                          </span>
                          <span className="tabular block text-meta text-text-2">
                            Version {version} ·{" "}
                            {releaseDate.format(new Date(date))}
                          </span>
                        </span>
                        <span className="grid size-9 shrink-0 place-items-center rounded-full bg-fill-2 text-text">
                          <IconDownload size={17} />
                        </span>
                      </a>
                    </li>
                  ))}
                </ul>
                {(!primary || preferred !== "macos-universal") && macHelp && (
                  <div className="glass-tile mt-2.5 rounded-[18px] px-[18px] py-2.5">
                    {macHelp}
                  </div>
                )}
              </section>
            )}
          </>
        ) : (
          <p className="glass-tile mt-8 w-full rounded-[18px] px-5 py-4 text-center text-body text-text-2">
            Es wurde noch keine Desktop-Version veröffentlicht.
          </p>
        )}
      </div>
    </main>
  );
}

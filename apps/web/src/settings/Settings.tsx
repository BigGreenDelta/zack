import { useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import { type FormEvent, useId, useState, useSyncExternalStore } from "react";
import { errorText, op, opKey } from "../lib/api";
import { useSignOut } from "../lib/auth-client";
import { shellQueries, useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { IconChevron, IconLogout } from "../ui/icons";
import { toast } from "../ui/Toast";
import { Areas } from "./Areas";
import { PushSettings } from "./PushSettings";
import { type Prefs, setPref, usePrefs } from "./prefs";
import { completeTick, copyTick } from "./sound";
import { Toggle } from "./Toggle";
import { VersionLine } from "./VersionLine";

/** The server's rule for handles (`slug` in packages/core). */
export const handlePattern = /^[a-z0-9][a-z0-9-]{0,79}$/;
export const handleRule =
  "Nur Kleinbuchstaben, Ziffern und Bindestriche, ohne Bindestrich am Anfang.";

let open = false;
const listeners = new Set<() => void>();
function setOpen(next: boolean) {
  open = next;
  for (const listener of listeners) listener();
}
/** Opens the settings dialog from anywhere (rail, palette). */
export const openSettings = () => setOpen(true);
export const closeSettings = () => setOpen(false);

function useOpen() {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => open,
    () => false,
  );
}

/** Settings: name and handle (stored on the actor), sounds (this device), push, sign out. */
export function SettingsDialog() {
  const isOpen = useOpen();
  return (
    <Dialog
      open={isOpen}
      onOpenChange={setOpen}
      title="Einstellungen"
      className="w-[min(460px,calc(100vw-32px))]"
    >
      {isOpen && (
        <>
          <OwnerAreas />
          <SettingsForm close={() => setOpen(false)} />
        </>
      )}
    </Dialog>
  );
}

function OwnerAreas() {
  const me = useMe();
  return me.kind === "human" && me.role === "owner" ? (
    <div className="px-6 pt-5">
      <Areas onNavigate={closeSettings} />
    </div>
  ) : null;
}

function SettingsForm({ close }: { close: () => void }) {
  const me = useMe();
  const client = useQueryClient();
  const signOut = useSignOut();
  const prefs = usePrefs();
  const [name, setName] = useState(me.name);
  const [handle, setHandle] = useState(me.handle);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const nameId = useId();
  const handleId = useId();
  const errorId = useId();
  const dirty = name.trim() !== me.name || handle.trim() !== me.handle;

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!dirty || busy) return;
    if (!handlePattern.test(handle.trim())) {
      setError(handleRule);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const next = await op("actor.update", {
        handle: me.handle,
        ...(name.trim() !== me.name ? { name: name.trim() } : {}),
        ...(handle.trim() !== me.handle ? { newHandle: handle.trim() } : {}),
      });
      client.setQueryData(shellQueries.me.queryKey, next);
      void client.invalidateQueries({ queryKey: opKey("actor.list") });
      toast("Gespeichert.");
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };

  const toggle = (key: keyof Prefs, value: boolean) => {
    setPref(key, value);
    if (key === "completeSound" && value) completeTick();
    if (key === "muteCopyTick" && !value) copyTick();
  };

  return (
    <div className="flex flex-col gap-7 px-6 pt-5 pb-6">
      <form onSubmit={save} className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={nameId} className="text-meta font-medium text-text-2">
            Name
          </label>
          <Input
            id={nameId}
            value={name}
            maxLength={fieldLimits.displayName}
            autoComplete="name"
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <label
            htmlFor={handleId}
            className="text-meta font-medium text-text-2"
          >
            Kürzel
          </label>
          <div className="relative">
            <span className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-body text-text-3">
              @
            </span>
            <Input
              id={handleId}
              value={handle}
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? errorId : undefined}
              onChange={(event) =>
                setHandle(event.target.value.toLowerCase().replace(/\s/g, ""))
              }
              className="pl-7 font-mono text-[14px]"
            />
          </div>
          <p className="text-[12px] text-text-3">
            Damit erwähnen und weisen dich andere zu, auch Agents.
          </p>
          <FieldMessage id={errorId}>{error}</FieldMessage>
        </div>
        <div className="flex justify-end">
          <Button type="submit" variant="primary" disabled={!dirty || busy}>
            {busy ? "Speichert …" : "Speichern"}
          </Button>
        </div>
      </form>

      <section aria-labelledby="sound" className="flex flex-col gap-1">
        <h3 id="sound" className="pb-1 text-eyebrow font-semibold text-text-3">
          Töne auf diesem Gerät
        </h3>
        <Toggle
          label="Ton beim Erledigen"
          hint="Ein leiser Klick, wenn du eine Aufgabe abhakst."
          checked={prefs.completeSound}
          onChange={(value) => toggle("completeSound", value)}
        />
        <Toggle
          label="Ton beim Prompt kopieren"
          hint="Der kurze Klick auf der Agents-Seite."
          checked={!prefs.muteCopyTick}
          onChange={(value) => toggle("muteCopyTick", !value)}
        />
      </section>

      <PushSettings />

      {me.role === "owner" && (
        <section aria-labelledby="workspace" className="flex flex-col gap-1">
          <h3
            id="workspace"
            className="pb-1 text-eyebrow font-semibold text-text-3"
          >
            Workspace
          </h3>
          <Link
            to="/meetings"
            onClick={close}
            className="flex min-h-12 items-center justify-between gap-4 rounded-control text-body"
          >
            <span>
              <span className="block font-medium text-text">Meetings</span>
              <span className="block text-meta text-text-2">
                Google Meet und Slack-Huddles verbinden, Regeln.
              </span>
            </span>
            <IconChevron className="shrink-0 text-text-2" />
          </Link>
        </section>
      )}

      <div className="flex items-center justify-between border-t border-line pt-4">
        <span className="min-w-0 truncate text-meta text-text-3">
          Angemeldet als @{me.handle}
        </span>
        <Button
          variant="ghost"
          icon={<IconLogout />}
          onClick={async () => {
            close();
            await signOut();
          }}
        >
          Abmelden
        </Button>
      </div>
      <VersionLine />
    </div>
  );
}

import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useId, useState, useSyncExternalStore } from "react";
import { errorText, op, opKey } from "../lib/api";
import { authClient } from "../lib/auth-client";
import { shellQueries, useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { IconLogout } from "../ui/icons";
import { toast } from "../ui/Toast";
import { type Prefs, setPref, usePrefs } from "./prefs";
import { completeTick, copyTick } from "./sound";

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

/** Settings: name and handle (stored on the actor), sounds (this device), sign out. */
export function SettingsDialog() {
  const isOpen = useOpen();
  return (
    <Dialog
      open={isOpen}
      onOpenChange={setOpen}
      title="Einstellungen"
      className="w-[min(440px,calc(100vw-32px))]"
    >
      {isOpen && <SettingsForm close={() => setOpen(false)} />}
    </Dialog>
  );
}

function SettingsForm({ close }: { close: () => void }) {
  const me = useMe();
  const client = useQueryClient();
  const navigate = useNavigate();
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
    <div className="flex flex-col gap-6 px-5 pt-5 pb-5">
      <form onSubmit={save} className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={nameId} className="text-meta text-text-2">
            Name
          </label>
          <Input
            id={nameId}
            value={name}
            maxLength={120}
            autoComplete="name"
            onChange={(event) => setName(event.target.value)}
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <label htmlFor={handleId} className="text-meta text-text-2">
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
        <h3
          id="sound"
          className="pb-1 text-eyebrow font-medium text-text-3 uppercase"
        >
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

      <div className="flex items-center justify-between border-t border-line pt-4">
        <span className="min-w-0 truncate text-meta text-text-3">
          Angemeldet als @{me.handle}
        </span>
        <Button
          variant="ghost"
          icon={<IconLogout />}
          onClick={async () => {
            close();
            await authClient.signOut();
            client.clear();
            await navigate({ to: "/login" });
          }}
        >
          Abmelden
        </Button>
      </div>
    </div>
  );
}

function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label className="flex min-h-12 cursor-default items-center gap-4 rounded-control py-1.5">
      <span className="min-w-0 flex-1">
        <span className="block text-body text-text">{label}</span>
        <span className="block text-meta text-text-3">{hint}</span>
      </span>
      <input
        type="checkbox"
        role="switch"
        aria-checked={checked}
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
        className="peer sr-only"
      />
      <span
        aria-hidden="true"
        className={cx(
          "relative h-[22px] w-[38px] shrink-0 rounded-full border transition-colors duration-150 ease-[var(--ease-out)] peer-focus-visible:ring-2 peer-focus-visible:ring-chrome/60 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-bg",
          checked
            ? "border-transparent bg-text-2"
            : "border-line-strong bg-white/[0.04]",
        )}
      >
        <span
          className={cx(
            "absolute top-1/2 left-[2px] size-4 -translate-y-1/2 rounded-full transition-transform duration-150 ease-[var(--ease-out)]",
            checked ? "translate-x-4 bg-bg" : "bg-text-3",
          )}
        />
      </span>
    </label>
  );
}

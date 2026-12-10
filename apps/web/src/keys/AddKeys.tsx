import { useQueryClient } from "@tanstack/react-query";
import { fieldLimits } from "@zack/core/text-limits";
import {
  type ClipboardEvent,
  type FormEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { useLanguage, useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { playSound } from "../settings/sound";
import { useFileTaker } from "../shell/file-places";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, field, Input } from "../ui/Input";
import { toast } from "../ui/Toast";
import {
  bundleSlug,
  type EnvBlock,
  envFileText,
  isEnvBlock,
  keyName,
  normalizeName,
  parseEnvBlock,
} from "./env";
import { bundleLabel, listNames, type Overview, storedNote } from "./model";
import { type Saved, saveSteps } from "./save";

const NEW = "\u0000new";

/**
 * Adding keys: a name and a masked value, or a pasted or dropped .env block
 * that shows the names it found (never the values). Names that exist already
 * are listed as such and left alone unless their value should be replaced.
 */
export function AddKeys({
  open,
  onOpenChange,
  file,
  overview,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** A file dropped on the Keys page, read as if its text had been pasted. */
  file?: File | null;
  overview: Overview;
  onSaved: (name: string | null, bundle: string) => void;
}) {
  const t = useT();
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("webKeys.schluesselHinzufuegen")}
      description={t("webKeys.nameUndWertEine")}
    >
      {open && (
        <Form
          file={file ?? null}
          overview={overview}
          onDone={(name, bundle) => {
            onOpenChange(false);
            onSaved(name, bundle);
          }}
        />
      )}
    </Dialog>
  );
}

function Form({
  file,
  overview,
  onDone,
}: {
  file: File | null;
  overview: Overview;
  onDone: (name: string | null, bundle: string) => void;
}) {
  const language = useLanguage();
  const t = useT();
  const client = useQueryClient();
  const own = overview.bundles.filter((b) => b.mine && !b.personal);
  const personal = overview.bundles.find((b) => b.mine && b.personal);
  const [name, setName] = useState("");
  const [hasValue, setHasValue] = useState(false);
  const [target, setTarget] = useState("");
  const [fresh, setFresh] = useState({ name: "", purpose: "" });
  const [block, setBlock] = useState<EnvBlock | null>(null);
  const [replace, setReplace] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const value = useRef<HTMLInputElement>(null);
  const ids = useId();
  // Values of a pasted block wait here for the one save; never in state.
  const pasted = useRef<Map<string, string>>(new Map());
  // What a failed save already did, so the retry continues from there.
  const saved = useRef<Saved>(new Map());
  // Each file read counts up; Save and closing count too, so a read that
  // resolves after them changes nothing.
  const reads = useRef(0);
  const saving = useRef(false);
  useEffect(
    () => () => {
      reads.current++;
      pasted.current.clear();
    },
    [],
  );

  // A name is unique within its collection only: another project may have
  // its own DATABASE_URL. So only the chosen collection can already have it.
  const into =
    target === NEW
      ? undefined
      : target
        ? overview.bundles.find((b) => b.name === target)
        : personal;
  const holder = (key: string) =>
    into?.keys.some((k) => k.name === key) ? into : undefined;
  const holderOf = holder(name);

  /** Shows the names of an .env block and keeps its values for the save. */
  const takeBlock = (text: string) => {
    const parsed = parseEnvBlock(text);
    if (
      !parsed.entries.length &&
      !parsed.invalid.length &&
      !parsed.empty.length
    )
      return false;
    pasted.current = new Map(parsed.entries.map((e) => [e.name, e.value]));
    setBlock({
      entries: parsed.entries.map((e) => ({ name: e.name, value: "" })),
      invalid: parsed.invalid,
      empty: parsed.empty,
    });
    setReplace([]);
    setError(null);
    return true;
  };

  const onPaste = (
    event: ClipboardEvent<HTMLInputElement>,
    from: "name" | "value",
  ) => {
    const text = event.clipboardData.getData("text");
    const multi = /\n/.test(text.trim());
    if (!(multi || (from === "name" && isEnvBlock(text)))) return;
    if (takeBlock(text)) event.preventDefault();
  };

  // A dropped file goes where pasted text goes; its text is never kept.
  const takeFile = async (dropped: File) => {
    if (saving.current) return;
    const turn = ++reads.current;
    const text = await envFileText(dropped);
    if (turn !== reads.current) return;
    if (text !== null && takeBlock(text)) playSound("drop");
    else {
      playSound("error");
      setError(
        t(text === null ? "fileDrop.unreadable" : "fileDrop.noKeysInFile"),
      );
    }
  };
  // While saving, the dialog takes no file: the save is for what was shown.
  useFileTaker(
    "add-keys",
    busy ? null : { take: ([dropped]) => void takeFile(dropped) },
  );
  // A file dropped on the page opens the dialog with it; if the effect runs
  // again (a new file, development's double run), only the last read counts.
  // biome-ignore lint/correctness/useExhaustiveDependencies: read when the file changes
  useEffect(() => {
    if (file) void takeFile(file);
  }, [file]);

  const bundleName = async () => {
    // Always name the collection: the same name may live in several.
    if (target !== NEW) return target || "personal";
    const slug = bundleSlug(fresh.name);
    if (!slug) throw new Error(t("webKeys.missingCollectionName"));
    return slug;
  };
  const createBundle = async (slug: string, names: string[]) => {
    await op("key.create", {
      bundle: slug,
      purpose: fresh.purpose.trim() || fresh.name.trim(),
      variables: names,
    });
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    // Exactly the values on screen now; a later drop or paste cannot reach them.
    const values = new Map(pasted.current);
    reads.current++;
    saving.current = true;
    setBusy(true);
    setError(null);
    try {
      const bundle = await bundleName();
      if (block) {
        const fresh = block.entries.filter((e) => !holder(e.name));
        const replaced = block.entries.filter(
          (e) => holder(e.name) && replace.includes(e.name),
        );
        const entries = (list: { name: string }[]) =>
          list.map((e) => ({
            name: e.name,
            credential: values.get(e.name) ?? "",
          }));
        if (!fresh.length && !replaced.length)
          throw new Error(t("webKeys.nothingToSave"));
        const names = (list: { name: string }[]) => list.map((e) => e.name);
        await saveSteps(
          [
            ...(bundle && target === NEW && fresh.length
              ? [
                  {
                    id: `create:${bundle}`,
                    done: t("webKeys.sammlungAngelegt", { bundle }),
                    run: () => createBundle(bundle, names(fresh)),
                  },
                ]
              : []),
            ...(fresh.length
              ? [
                  {
                    id: `import:${bundle ?? ""}:${names(fresh)}`,
                    done: t("webKeys.savedKeys", {
                      names: listNames(names(fresh), language),
                    }),
                    run: () =>
                      op("key.import", { entries: entries(fresh), bundle }),
                  },
                ]
              : []),
            // Existing names stay where they are; only their value changes.
            ...(replaced.length
              ? [
                  {
                    id: `replace:${names(replaced)}`,
                    done: t("webKeys.replacedKeys", {
                      names: listNames(names(replaced), language),
                    }),
                    run: () =>
                      op("key.import", {
                        entries: entries(replaced),
                        bundle,
                        overwrite: true,
                      }),
                  },
                ]
              : []),
          ],
          saved.current,
          language,
        );
        pasted.current.clear();
        saved.current.clear();
        toast(
          t("webKeys.savedKeysToast", {
            names: listNames(
              [...fresh, ...replaced].map((e) => e.name),
              language,
            ),
          }),
        );
        await client.invalidateQueries({ queryKey: ["op"] });
        onDone(null, bundle === "personal" ? (personal?.name ?? "") : bundle);
        return;
      }
      const key = normalizeName(name);
      const input = value.current;
      if (!keyName.test(key)) throw new Error(t("webKeys.invalidKeyName"));
      if (!input?.value) throw new Error(t("webKeys.missingValue"));
      if (holderOf)
        throw new Error(
          t("webKeys.keyExistsElsewhere", {
            key,
            collection: bundleLabel(holderOf, language),
          }),
        );
      const credential = input.value;
      await saveSteps(
        [
          ...(bundle && target === NEW
            ? [
                {
                  id: `create:${bundle}`,
                  done: t("webKeys.sammlungAngelegt", { bundle }),
                  run: () => createBundle(bundle, [key]),
                },
              ]
            : []),
          {
            id: `set:${bundle ?? ""}:${key}`,
            done: t("webKeys.savedKeys", { names: key }),
            // Straight from the masked field to the server, never into React state.
            run: () => op("key.set", { name: key, bundle, credential }),
          },
        ],
        saved.current,
        language,
      );
      saved.current.clear();
      input.value = "";
      toast(t("webKeys.savedKeysToast", { names: key }));
      await client.invalidateQueries({ queryKey: ["op"] });
      onDone(key, bundle === "personal" ? (personal?.name ?? "") : bundle);
    } catch (failure) {
      setError(
        failure instanceof Error && !("code" in failure)
          ? failure.message
          : errorText(failure),
      );
    } finally {
      saving.current = false;
      values.clear();
      setBusy(false);
    }
  };

  const ready = block
    ? block.entries.some((e) => !holder(e.name) || replace.includes(e.name))
    : !!name.trim() && hasValue;

  return (
    <form
      onSubmit={submit}
      data-file-drop="add-keys"
      className="flex flex-col gap-4 px-6 pt-4 pb-6"
    >
      {block ? (
        <div className="flex flex-col gap-2">
          <p className="text-body text-text-2">
            {block.entries.length === 0
              ? t("webKeys.keineWerteGefunden")
              : block.entries.length === 1
                ? t("webKeys.text1NameGefundenDie")
                : t("webKeys.namenGefundenDieWerte", {
                    length: block.entries.length,
                  })}
          </p>
          {block.entries.length > 0 && (
            <ul className="well flex max-h-[40vh] flex-col overflow-y-auto rounded-[14px] px-3.5 py-1.5">
              {block.entries.map((entry) => {
                const at = holder(entry.name);
                return (
                  <li
                    key={entry.name}
                    className="flex min-h-10 items-center gap-3 border-b border-line py-1 last:border-0 max-sm:flex-wrap"
                  >
                    <span className="min-w-0 flex-1 font-mono [overflow-wrap:anywhere] text-[13.5px] text-text">
                      {entry.name}
                    </span>
                    {at ? (
                      <label className="flex shrink-0 items-center gap-2 text-meta text-text-2 max-sm:basis-full">
                        <input
                          type="checkbox"
                          className="size-[18px] accent-[var(--color-strom)]"
                          checked={replace.includes(entry.name)}
                          onChange={(event) =>
                            setReplace((current) =>
                              event.target.checked
                                ? [...current, entry.name]
                                : current.filter((n) => n !== entry.name),
                            )
                          }
                        />
                        {t("webKeys.gibtEsSchonIn", {
                          bundleLabel: bundleLabel(at, language),
                        })}
                      </label>
                    ) : (
                      <span className="shrink-0 text-meta text-minze">
                        {t("webKeys.neu")}
                      </span>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
          {block.empty.length > 0 && (
            <p className="text-meta text-text-3">
              {t("webKeys.ohneWertUebersprungen", {
                join: block.empty.join(", "),
              })}
            </p>
          )}
          {block.invalid.length > 0 && (
            <p className="text-meta text-text-3">
              {t("webKeys.uebersprungenNamenBestehenAus", {
                join: block.invalid.join(", "),
              })}
            </p>
          )}
          <Button
            variant="ghost"
            size="sm"
            className="self-start"
            onClick={() => {
              pasted.current.clear();
              setBlock(null);
            }}
          >
            {t("webKeys.dochNurEinenSchluessel")}
          </Button>
        </div>
      ) : (
        <>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor={`${ids}-name`}
              className="text-meta font-medium text-text-2"
            >
              {t("settings.name")}
            </label>
            <Input
              id={`${ids}-name`}
              autoFocus
              value={name}
              maxLength={80}
              spellCheck={false}
              autoComplete="off"
              autoCapitalize="characters"
              placeholder="SPEECH_API_KEY"
              onPaste={(event) => onPaste(event, "name")}
              onChange={(event) => {
                setName(event.target.value);
                setError(null);
              }}
              onBlur={() => setName((current) => normalizeName(current))}
              className="font-mono text-[14px] pointer-coarse:text-base"
            />
            {holderOf && (
              <span className="text-meta text-text-3">
                {t("webKeys.gibtEsSchonIn2", {
                  normalizeName: normalizeName(name),
                  bundleLabel: bundleLabel(holderOf, language),
                })}
              </span>
            )}
          </div>
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor={`${ids}-value`}
              className="text-meta font-medium text-text-2"
            >
              {t("webKeys.wert")}
            </label>
            <Input
              id={`${ids}-value`}
              ref={value}
              type="password"
              autoComplete="new-password"
              spellCheck={false}
              maxLength={fieldLimits.credential}
              placeholder={t("webKeys.wertEinfuegen")}
              onPaste={(event) => onPaste(event, "value")}
              onChange={(event) => {
                setHasValue(!!event.target.value);
                setError(null);
              }}
              className="font-mono text-[14px] pointer-coarse:text-base"
            />
            <span className="text-meta text-text-3">{t(storedNote)}</span>
          </div>
        </>
      )}
      <label className="flex flex-col gap-1.5">
        <span className="text-meta font-medium text-text-2">
          {t("webKeys.wo")}
        </span>
        <select
          className={cx(field, "select-field h-11")}
          value={target}
          onChange={(event) => setTarget(event.target.value)}
        >
          <option value="">{t("webKeys.nurFuerDich")}</option>
          {own.map((b) => (
            <option key={b.name} value={b.name}>
              {t("webKeys.sammlung")} {b.name}
            </option>
          ))}
          <option value={NEW}>{t("webKeys.neueSammlungFuerDas")}</option>
        </select>
        <span className="text-meta text-text-3">
          {target === ""
            ? t("webKeys.nurDuSiehstIhn")
            : target === NEW
              ? t("webKeys.eineSammlungTeilstDu")
              : t("webKeys.nutzenDuerfenWerZugriff", { target })}
        </span>
      </label>
      {target === NEW && (
        <div className="flex gap-2 max-sm:flex-col">
          <Input
            value={fresh.name}
            maxLength={fieldLimits.slug}
            placeholder={t("webKeys.nameZBStaging")}
            aria-label={t("webKeys.nameDerNeuenSammlung")}
            onChange={(event) =>
              setFresh((f) => ({ ...f, name: event.target.value }))
            }
            className="pointer-coarse:text-base sm:max-w-[40%]"
          />
          <Input
            value={fresh.purpose}
            maxLength={fieldLimits.keyPurpose}
            placeholder={t("webKeys.wofuerZBSprach")}
            aria-label={t("webKeys.wofuerDieSammlungIst")}
            onChange={(event) =>
              setFresh((f) => ({ ...f, purpose: event.target.value }))
            }
            className="min-w-0 flex-1 pointer-coarse:text-base"
          />
        </div>
      )}
      <FieldMessage>{error}</FieldMessage>
      <div className="flex justify-end">
        <Button type="submit" variant="primary" disabled={!ready || busy}>
          {block
            ? t("webKeys.saveCount", {
                count: block.entries.filter(
                  (e) => !holder(e.name) || replace.includes(e.name),
                ).length,
              })
            : t("settings.save")}
        </Button>
      </div>
    </form>
  );
}

import { useQuery } from "@tanstack/react-query";
import { Fragment, useEffect, useState } from "react";
import { useMe } from "../shell/data";
import { PageColumn, PageHeader } from "../shell/PageHeader";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { EmptyState } from "../ui/EmptyState";
import { IconKey, IconPlus } from "../ui/icons";
import { AddKeys } from "./AddKeys";
import { BundleSheet, KeySheet } from "./KeySheet";
import {
  accessWords,
  ago,
  type Bundle,
  bundleLabel,
  grantee,
  type KeyRow,
  liveBundles,
  nextGrantEnd,
  overviewQuery,
  until,
} from "./model";

type Open =
  | { kind: "key"; bundle: string; name: string }
  | { kind: "bundle"; bundle: string }
  | null;

/**
 * The team's keys: one group per bundle, a row per key. A key opens its
 * sheet (value, access, grants, history of values); adding takes a name and
 * a masked value, or a pasted .env block.
 */
export function KeysPage() {
  const me = useMe();
  const { data, isError } = useQuery(overviewQuery);
  const [adding, setAdding] = useState(false);
  const [open, setOpen] = useState<Open>(null);
  // A grant stops showing as running the moment it ends.
  const [now, setNow] = useState(() => new Date());
  const wait = nextGrantEnd(data?.bundles ?? [], now);
  useEffect(() => {
    if (wait === null) return;
    const timer = setTimeout(() => setNow(new Date()), wait + 250);
    return () => clearTimeout(timer);
  }, [wait]);
  const bundles = liveBundles(data?.bundles ?? [], now)
    .filter((b) => b.keys.length || (b.mine && !b.personal))
    // Shared bundles first, then the person's own keys.
    .toSorted(
      (a, b) =>
        Number(a.personal) - Number(b.personal) ||
        a.name.localeCompare(b.name, "de"),
    );
  const count = bundles.reduce((sum, b) => sum + b.keys.length, 0);
  const live = bundles.reduce((sum, b) => sum + b.grants.length, 0);
  const openBundle = bundles.find((b) => open && b.name === open.bundle) as
    | Bundle
    | undefined;
  const openKey =
    open?.kind === "key"
      ? openBundle?.keys.find((k) => k.name === open.name)
      : undefined;

  return (
    <PageColumn>
      <PageHeader
        title="Schlüssel"
        meta={
          count
            ? `${count} ${count === 1 ? "Schlüssel" : "Schlüssel"}${live ? ` · ${live} ${live === 1 ? "Freigabe läuft" : "Freigaben laufen"}` : ""}`
            : "API-Schlüssel und Tokens des Teams, verschlüsselt"
        }
        actions={
          count > 0 && (
            <Button icon={<IconPlus />} onClick={() => setAdding(true)}>
              Hinzufügen
            </Button>
          )
        }
      />
      {isError && (
        <p role="alert" className="text-body text-text-2">
          Die Schlüssel konnten nicht geladen werden. Lade die Seite neu.
        </p>
      )}
      {data && !count && (
        <EmptyState
          className="min-h-[40vh]"
          hint="Hier liegen API-Schlüssel und Tokens, verschlüsselt. Braucht ein Agent einen, fragt er danach, und du gibst ihn in der Inbox frei. Den Wert sieht er dabei nie im Chat."
          action={
            <Button variant="primary" onClick={() => setAdding(true)}>
              Ersten Schlüssel hinzufügen
            </Button>
          }
        >
          Noch keine Schlüssel.
        </EmptyState>
      )}
      <div className="flex flex-col gap-8">
        {bundles.map((bundle) => (
          <BundleGroup
            key={bundle.name}
            bundle={bundle}
            me={me.id}
            onOpenKey={(name) =>
              setOpen({ kind: "key", bundle: bundle.name, name })
            }
            onOpenBundle={() =>
              setOpen({ kind: "bundle", bundle: bundle.name })
            }
          />
        ))}
      </div>
      {data && (
        <AddKeys
          open={adding}
          onOpenChange={setAdding}
          overview={data}
          onSaved={(name, bundle) =>
            name ? setOpen({ kind: "key", bundle, name }) : undefined
          }
        />
      )}
      {data && (
        <KeySheet
          overview={data}
          bundle={open?.kind === "key" ? openBundle : undefined}
          entry={openKey}
          onClose={() => setOpen(null)}
          onOpenBundle={(name) => setOpen({ kind: "bundle", bundle: name })}
          onMoved={(name, bundle) => setOpen({ kind: "key", bundle, name })}
        />
      )}
      {data && (
        <BundleSheet
          overview={data}
          bundle={open?.kind === "bundle" ? openBundle : undefined}
          onClose={() => setOpen(null)}
          onOpenKey={(bundle, name) => setOpen({ kind: "key", bundle, name })}
        />
      )}
    </PageColumn>
  );
}

function BundleGroup({
  bundle,
  me,
  onOpenKey,
  onOpenBundle,
}: {
  bundle: Bundle;
  me: string;
  onOpenKey: (name: string) => void;
  onOpenBundle: () => void;
}) {
  const who = accessWords(bundle, me);
  return (
    <section aria-label={bundleLabel(bundle)}>
      <button
        type="button"
        onClick={onOpenBundle}
        className="group flex w-full min-w-0 flex-col items-start rounded-[10px] px-3 pb-2 text-left outline-none focus-visible:outline-solid"
      >
        <span className="flex w-full items-baseline gap-2">
          <span className="min-w-0 [overflow-wrap:anywhere] text-eyebrow font-semibold text-text-2 group-hover:text-text">
            {bundleLabel(bundle)}
          </span>
          <span className="text-eyebrow text-text-3 tabular">
            {bundle.keys.length}
          </span>
        </span>
        {!bundle.personal && bundle.purpose && (
          <span className="line-clamp-2 text-meta text-text-3">
            {bundle.purpose}
          </span>
        )}
        <span className="text-meta text-text-3">
          {bundle.personal
            ? "Nur du und deine Agents nach deiner Freigabe."
            : `Nutzen dürfen: ${who.join(", ")}${bundle.alwaysAsk ? " · immer fragen" : ""}`}
        </span>
      </button>
      {bundle.keys.length ? (
        <ul className="flex flex-col">
          {bundle.keys.map((entry) => (
            <KeyLine
              key={entry.name}
              entry={entry}
              bundle={bundle}
              me={me}
              onOpen={() => onOpenKey(entry.name)}
            />
          ))}
        </ul>
      ) : (
        <p className="px-3 text-meta text-text-3">
          Noch leer. Beim Hinzufügen kannst du diese Sammlung wählen.
        </p>
      )}
    </section>
  );
}

function KeyLine({
  entry,
  bundle,
  me,
  onOpen,
}: {
  entry: KeyRow;
  bundle: Bundle;
  me: string;
  onOpen: () => void;
}) {
  const grants = bundle.grants.filter((g) => g.names.includes(entry.name));
  const next = grants[0];
  return (
    <li>
      <button
        type="button"
        onClick={onOpen}
        className="press flex min-h-12 w-full min-w-0 items-center gap-3 rounded-[14px] px-3 py-2 text-left outline-none transition-colors duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid max-sm:flex-wrap max-sm:gap-y-0.5"
      >
        <IconKey size={14} className="shrink-0 text-text-3" />
        <span className="min-w-0 flex-1 font-mono [overflow-wrap:anywhere] text-[14px] text-text">
          <KeyName name={entry.name} />
        </span>
        <span
          className={cx(
            "shrink-0 text-meta tabular max-sm:basis-full max-sm:pl-[26px]",
            next ? "text-text-2" : "text-text-3",
          )}
          suppressHydrationWarning
        >
          {next ? (
            <>
              <span
                aria-hidden="true"
                className="mr-1.5 inline-block size-1.5 -translate-y-px rounded-full bg-strom shadow-[0_0_8px_rgb(111_157_255/0.8)]"
              />
              {grantee(next, me)} bis {until(next.until ?? "")}
              {grants.length > 1 && ` · +${grants.length - 1}`}
            </>
          ) : entry.changedAt ? (
            `geändert ${ago(entry.changedAt)}`
          ) : (
            "noch kein Wert"
          )}
        </span>
      </button>
    </li>
  );
}

/** A key name that may wrap after its underscores, so a long name keeps its ending in view. */
function KeyName({ name }: { name: string }) {
  return name.split("_").map((part, i) =>
    i ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: parts of one fixed name
      <Fragment key={i}>
        _<wbr />
        {part}
      </Fragment>
    ) : (
      part
    ),
  );
}

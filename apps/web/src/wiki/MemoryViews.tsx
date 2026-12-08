import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { opQuery } from "../lib/api";
import { ImportReview } from "./ImportReview";
import { MemoryArchive } from "./MemoryArchive";

/** The two quiet views behind the page tree: archive and import review. */
export type MemoryView = "archiv" | "import";

export const memoryViews: readonly MemoryView[] = ["archiv", "import"];

/** Quiet links at the foot of the page tree; the import link shows only when a batch exists. */
export function MemoryViewLinks() {
  const { data: batches = [] } = useQuery(
    opQuery("doc.import_list", { limit: 10 }),
  );
  const pending = batches.reduce((sum, b) => sum + b.pendingTotal, 0);
  const link =
    "rounded-md px-2.5 py-1 text-meta text-text-3 outline-none transition-colors hover-fine:text-text-2 focus-visible:outline-solid";
  return (
    <nav
      aria-label="Weitere Wiki-Ansichten"
      className="flex flex-wrap gap-1 pt-2"
    >
      <Link to="/wiki" search={{ ansicht: "archiv" }} className={link}>
        Archiv & Ruhend
      </Link>
      {batches.length > 0 && (
        <Link to="/wiki" search={{ ansicht: "import" }} className={link}>
          {pending > 0 ? `Import-Prüfung (${pending})` : "Import-Prüfung"}
        </Link>
      )}
    </nav>
  );
}

/** One of the quiet views, with a way back to the pages. */
export function MemoryViewPage({ view }: { view: MemoryView }) {
  return (
    <>
      <Link
        to="/wiki"
        className="mb-4 inline-block rounded-md text-meta text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid"
      >
        ← Alle Seiten
      </Link>
      {view === "archiv" ? <MemoryArchive /> : <ImportReview />}
    </>
  );
}

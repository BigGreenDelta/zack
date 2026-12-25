import { useT } from "../i18n";

/** Says so where a list of pages stops before its end; else nothing. */
export function EndsEarly({ shown, of }: { shown: number; of?: number }) {
  const t = useT();
  if (of !== undefined && of <= shown) return null;
  return (
    <p className="px-2.5 py-1 text-meta text-text-3">
      {of === undefined
        ? t("webWiki.firstPages", { shown })
        : t("webWiki.somePages", { shown, count: of })}
    </p>
  );
}

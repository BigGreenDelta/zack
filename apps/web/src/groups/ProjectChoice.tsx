import { useId } from "react";
import { useT } from "../i18n";
import { cx } from "../ui/cx";
import {
  type AgentProjects,
  type Choice,
  choiceRows,
  withProject,
} from "./agent-model";

const radio =
  "flex items-start gap-3 rounded-card bg-fill-1 px-3 py-2.5 has-checked:bg-fill-3";
const accent = "accent-[var(--color-strom)]";

/** "Same as me", or a list of projects with view or edit for each. */
export function ProjectChoice({
  data,
  value,
  onChange,
}: {
  data: AgentProjects;
  value: Choice;
  onChange: (next: Choice) => void;
}) {
  const t = useT();
  const name = useId();
  const rows = choiceRows(data.projects, value ?? []);
  // Somebody else's agent never gets more: not everything back either.
  const fixed = !!data.person && data.chosen !== null;
  return (
    <div className="flex flex-col gap-2">
      <label className={cx(radio, fixed && "opacity-50")}>
        <input
          type="radio"
          name={name}
          checked={value === null}
          disabled={fixed}
          onChange={() => onChange(null)}
          className={cx("mt-1", accent)}
        />
        <span className="min-w-0">
          <span className="block text-body text-text">
            {data.person
              ? t("groups.agentSameAs", { person: data.person })
              : t("groups.agentSame")}
          </span>
          <span className="block text-meta text-text-2">
            {data.person
              ? t("groups.agentSameAsDetail", { person: data.person })
              : t("groups.agentSameDetail")}
          </span>
        </span>
      </label>
      <label className={radio}>
        <input
          type="radio"
          name={name}
          checked={value !== null}
          onChange={() => onChange(data.chosen ?? [])}
          className={cx("mt-1", accent)}
        />
        <span className="min-w-0">
          <span className="block text-body text-text">
            {t("groups.agentOnly")}
          </span>
          <span className="block text-meta text-text-2">
            {t("groups.agentOnlyDetail")}
          </span>
        </span>
      </label>
      {value && (
        <>
          <ul className="well max-h-80 contain-inline-size overflow-y-auto rounded-card px-3 py-1">
            {rows.map((row) => (
              <li
                key={row.slug}
                className="flex min-h-11 items-center gap-2"
                style={{ paddingLeft: row.depth * 20 }}
              >
                <label className="flex min-h-11 min-w-0 flex-1 cursor-pointer items-center gap-2.5">
                  <input
                    type="checkbox"
                    checked={row.level !== null}
                    // It comes with the project above.
                    disabled={row.from !== null}
                    onChange={(event) =>
                      onChange(
                        withProject(
                          value,
                          row.slug,
                          event.target.checked ? row.most : null,
                        ),
                      )
                    }
                    className={cx("size-4 shrink-0", accent)}
                  />
                  <span className="min-w-0 py-1 text-body break-words text-text">
                    {row.name}
                  </span>
                </label>
                {row.level && row.most === "view" && (
                  <span className="shrink-0 px-3 text-meta text-text-2">
                    {t("groups.levelView")}
                  </span>
                )}
                {row.level && row.most === "edit" && (
                  <fieldset className="contents">
                    <legend className="sr-only">{row.name}</legend>
                    <div className="segmented shrink-0">
                      {(["view", "edit"] as const).map((level) => (
                        <button
                          key={level}
                          type="button"
                          aria-pressed={row.level === level}
                          onClick={() =>
                            onChange(withProject(value, row.slug, level))
                          }
                          className="segment px-2 text-meta outline-none focus-visible:outline-solid"
                        >
                          {t(
                            level === "view"
                              ? "groups.levelView"
                              : "groups.levelEdit",
                          )}
                        </button>
                      ))}
                    </div>
                  </fieldset>
                )}
              </li>
            ))}
          </ul>
          {value.length === 0 && (
            <p role="status" className="px-3 text-meta text-text-2">
              {t("groups.agentNone")}
            </p>
          )}
        </>
      )}
    </div>
  );
}

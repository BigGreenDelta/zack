import { useT } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import {
  type Group,
  type Level,
  levelKey,
  type Overview,
  type ProjectRow,
  type sideEffects,
} from "./model";

export type SeveralQuestion = ReturnType<typeof sideEffects> & {
  count: number;
  level: Level;
};

/** Before several projects change at once: what that does to everyone else. */
export function SetSeveral({
  open,
  ...rest
}: {
  open: boolean;
  /** Kept while the dialog closes. */
  question?: SeveralQuestion;
  group: Group;
  overview: Overview;
  answer: (yes: boolean) => void;
}) {
  const t = useT();
  const { question, answer } = rest;
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && answer(false)}
      title={
        question
          ? t("groups.severalTitle", {
              count: question.count,
              group: rest.group.name,
              level: t(levelKey[question.level]),
            })
          : ""
      }
      className="sm:w-[min(460px,calc(100vw-32px))]"
    >
      {question && <SeveralBody {...rest} question={question} />}
    </Dialog>
  );
}

export function SeveralBody({
  question,
  group,
  overview,
  answer,
}: {
  question: SeveralQuestion;
  group: Group;
  overview: Overview;
  answer: (yes: boolean) => void;
}) {
  const t = useT();
  const { closed, split, level } = question;
  const names = new Map(
    overview.projects.map(({ slug, name }) => [slug, name]),
  );
  const outside = overview.people
    .filter(
      ({ handle, owner, disabled }) =>
        !owner && !disabled && !group.members.includes(handle),
    )
    .map(({ name }) => name);
  return (
    <div className="flex flex-col gap-5 px-6 pt-2 pb-6">
      {closed.length > 0 && (
        <Part
          text={t("groups.severalCloses", {
            count: closed.length,
            group: group.name,
          })}
          note={
            outside.length
              ? t("groups.severalLose", { names: outside.join(", ") })
              : undefined
          }
          rows={closed}
        />
      )}
      {split.length > 0 && (
        <Part
          text={t("groups.severalSplit", { count: split.length })}
          rows={split}
          detail={({ rule }) =>
            t("groups.severalFollowed", {
              project: names.get(rule ?? "") ?? "",
            })
          }
        />
      )}
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={() => answer(false)}>
          {t("webUi.cancel")}
        </Button>
        <Button variant="primary" onClick={() => answer(true)}>
          {t("groups.severalConfirm", { level: t(levelKey[level]) })}
        </Button>
      </div>
    </div>
  );
}

function Part({
  text,
  note,
  rows,
  detail,
}: {
  text: string;
  note?: string;
  rows: ProjectRow[];
  detail?: (row: ProjectRow) => string;
}) {
  return (
    <div>
      <p className="text-body text-pretty text-text-2">{text}</p>
      {note && <p className="mt-1 text-body text-text">{note}</p>}
      <ul className="mt-2 flex flex-col gap-1.5">
        {rows.map((row) => (
          <li key={row.slug} className="text-body font-medium text-text">
            {row.name}
            {detail && (
              <span className="ml-2 text-meta font-normal text-text-2">
                {detail(row)}
              </span>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

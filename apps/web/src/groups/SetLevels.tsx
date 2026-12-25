import { useT } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import {
  type Choice,
  type Group,
  levelKey,
  type Overview,
  type ProjectRow,
  type sideEffects,
} from "./model";
import { useGroupName } from "./parts";

export type LevelQuestion = ReturnType<typeof sideEffects> & {
  group: Group;
  /** The chosen projects. */
  rows: ProjectRow[];
  level: Choice;
};

/** Before one project or several change: what that does to everyone else. */
export function SetLevels({
  open,
  question,
  overview,
  answer,
}: {
  open: boolean;
  /** Kept while the dialog closes. */
  question?: LevelQuestion;
  overview: Overview;
  answer: (yes: boolean) => void;
}) {
  const t = useT();
  const groupName = useGroupName();
  const title = ({ level, rows, group }: LevelQuestion) =>
    level === "parent"
      ? t("groups.parentTitle", { count: rows.length, project: rows[0].name })
      : t("groups.setTitle", {
          count: rows.length,
          project: rows[0].name,
          group: groupName(group),
          level: t(levelKey[level]),
        });
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && answer(false)}
      title={question ? title(question) : ""}
      className="sm:w-[min(460px,calc(100vw-32px))]"
    >
      {question && (
        <QuestionBody question={question} overview={overview} answer={answer} />
      )}
    </Dialog>
  );
}

export function QuestionBody({
  question,
  overview,
  answer,
}: {
  question: LevelQuestion;
  overview: Overview;
  answer: (yes: boolean) => void;
}) {
  const t = useT();
  const groupName = useGroupName();
  const { lost, gained, people, split, level, rows } = question;
  const names = new Map(
    overview.projects.map(({ slug, name }) => [slug, name]),
  );
  const listed = (changes: typeof lost) =>
    changes.map(({ row, groups }) => ({
      row,
      detail: groups.map(groupName).join(", "),
    }));
  return (
    <div className="flex flex-col gap-5 px-6 pt-2 pb-6">
      {level === "parent" && (
        <p className="text-body text-pretty text-text-2">
          {t("groups.parentBody", { count: rows.length })}
        </p>
      )}
      {split.length > 0 && (
        <Part
          text={t("groups.severalSplit", { count: split.length })}
          rows={split.map((row) => ({
            row,
            detail: t("groups.severalFollowed", {
              project: names.get(row.parent ?? "") ?? "",
            }),
          }))}
        />
      )}
      {lost.length > 0 && (
        <Part text={t("groups.groupsLose")} rows={listed(lost)} />
      )}
      {gained.length > 0 && (
        <Part text={t("groups.groupsGain")} rows={listed(gained)} />
      )}
      {people.length > 0 && (
        <p className="text-body text-pretty text-text">
          {t("groups.severalLose", { names: people.join(", ") })}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={() => answer(false)}>
          {t("webUi.cancel")}
        </Button>
        <Button variant="primary" onClick={() => answer(true)}>
          {level === "parent"
            ? t("groups.parentConfirm")
            : t("groups.severalConfirm", { level: t(levelKey[level]) })}
        </Button>
      </div>
    </div>
  );
}

function Part({
  text,
  rows,
}: {
  text: string;
  rows: { row: ProjectRow; detail: string }[];
}) {
  return (
    <div>
      <p className="text-body text-pretty text-text-2">{text}</p>
      <ul className="mt-2 flex flex-col gap-1.5">
        {rows.map(({ row, detail }) => (
          <li key={row.slug} className="text-body font-medium text-text">
            {row.name}
            <span className="ml-2 text-meta font-normal text-text-2">
              {detail}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

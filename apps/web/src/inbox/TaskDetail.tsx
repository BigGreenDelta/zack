import { statusLabel, timeAgo } from "../tasks/model";
import { History } from "../tasks/panel/History";
import { useTask } from "../tasks/queries";

const text = {
  why: "Warum du das siehst",
  text: "Der ganze Text",
  state: "Stand",
  by: "Angelegt von",
  to: "Zugewiesen an",
  nobody: "Niemand",
  comments: "Zuletzt dazu geschrieben",
  loading: "Wird geladen …",
  empty: "Kein weiterer Text.",
};

/**
 * What a card opens to, in place: the whole text, why it is here, the task's
 * state and what happened so far. Read only; it fetches when it opens.
 */
export function TaskDetail({
  num,
  why,
  body,
}: {
  num: number;
  why?: string;
  body?: string;
}) {
  const { data, isPending } = useTask(num);
  const full = data?.body?.trim() || body?.trim();
  const comments = (data?.comments ?? []).slice(-3);
  return (
    <div className="grid gap-4 text-[15px] leading-[22px]">
      {why && <Section name={text.why}>{why}</Section>}
      <Section name={text.text}>
        <span className="whitespace-pre-line break-words">
          {full || (isPending ? text.loading : text.empty)}
        </span>
      </Section>
      {data && (
        <Section name={text.state}>
          <span className="font-semibold">{statusLabel[data.status]}</span>
          <span className="block text-meta text-text-2">
            {text.by} {data.creatorName} · {timeAgo(data.createdAt)}
            <br />
            {text.to} {data.assigneeName ?? text.nobody}
          </span>
        </Section>
      )}
      {comments.length > 0 && (
        <Section name={text.comments}>
          <ul className="grid gap-1.5">
            {comments.map((comment) => (
              <li key={comment.id} className="text-text-2">
                <span className="text-text">{comment.author}</span>{" "}
                {comment.body}
              </li>
            ))}
          </ul>
        </Section>
      )}
      <History num={num} />
    </div>
  );
}

function Section({
  name,
  children,
}: {
  name: string;
  children: React.ReactNode;
}) {
  return (
    <section className="grid gap-0.5">
      <h3 className="text-meta font-semibold text-text-2">{name}</h3>
      <div className="text-text">{children}</div>
    </section>
  );
}

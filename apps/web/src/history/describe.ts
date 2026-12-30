import type { OpOutput } from "@zack/core";
import { type Area, areaDefinitions } from "@zack/core/area-definitions";
import { connectionName } from "@zack/core/connection-name";
import { markdownText } from "@zack/core/markdown-text";
import {
  formatClock,
  formatDate,
  type Language,
  type PlainKey,
  translator,
} from "@zack/i18n";
import { jobLabelKey } from "../agents/ChoreActivity";
import { describeField, describeValues } from "../fields/history";
import { describeGroups } from "../groups/history";
import { readerZone } from "../i18n/zone";
import { priorityKey, sideKey, statusKey, weightKey } from "../tasks/labels";
import { type Actor, type Project, taskId } from "../tasks/model";

export type HistoryEvent = OpOutput<"history.list">[number];
type Snapshot = Record<string, unknown>;

/** Where a click on an entry leads. */
export type Target =
  | { to: "task"; num: number }
  | { to: "doc"; slug: string }
  | { to: "project"; slug: string; timeline?: boolean }
  | { to: "idea"; num: number }
  | { to: "saved"; id: string };

export type Description = {
  /** What happened, after the actor's name: "completed Z-12" / "hat Z-12 erledigt". */
  text: string;
  /** One quiet line of context, e.g. the task title. */
  detail?: string;
  target?: Target;
};

export type Lookup = {
  task: (id: unknown) => { num: number; title: string } | undefined;
  project: (id: unknown) => Project | undefined;
  actor: (id: unknown) => Actor | undefined;
  idea?: (id: unknown) => { num: number; title: string } | undefined;
  /** An earlier event in the loaded feed, for "undone" / "rückgängig gemacht". */
  event: (id: string) => HistoryEvent | undefined;
  /** The viewer's person: only their own personal keys are "your"/"deine". */
  me?: string;
  language?: Language;
};

const str = (value: unknown) => (typeof value === "string" ? value : "");

const areaNameKey: Record<Area, PlainKey> = {
  time: "areas.timeName",
  ideas: "areas.ideasName",
  asse: "areas.asseName",
  wiki: "areas.wikiName",
  runner: "areas.runnerName",
  slack: "areas.slackName",
  privat: "areas.privatName",
  meetings: "areas.meetingsName",
  hub: "areas.hubName",
  keys: "areas.keysName",
  profile: "areas.profileName",
};

function longDate(value: string, language: Language) {
  return formatDate(language, new Date(`${value}T12:00:00`), {
    day: "numeric",
    month: "long",
    year: "numeric",
  });
}

/** First non-empty line of a note or observation, quoted for scannable feeds. */
export function excerpt(
  value: unknown,
  max = 96,
  language: Language,
): string | undefined {
  const line = markdownText(str(value))
    .split(/\r?\n/)
    .map((part) => part.trim())
    .find(Boolean);
  if (!line) return undefined;
  const compact = line.replace(/\s+/g, " ");
  const short =
    compact.length > max ? `${compact.slice(0, max - 1).trimEnd()}…` : compact;
  return translator(language)("webHistory.quote", { text: short });
}

function joinDetail(...parts: Array<string | undefined | null | false>) {
  const clean = parts.filter((part): part is string => Boolean(part));
  return clean.length ? clean.join(" · ") : undefined;
}

/**
 * What an entity is called after "changed". `null` is bookkeeping: it means
 * nothing to a person and stays out of the feed.
 */
const entityKey: Record<HistoryEvent["entity"], PlainKey | null> = {
  task: "webHistory.entityTask",
  comment: "webHistory.entityComment",
  project: "webHistory.entityProject",
  doc: "webHistory.entityDoc",
  timeline: "webHistory.entityTimeline",
  actor: "webHistory.entityActor",
  source: "webHistory.entitySource",
  task_link: "webHistory.entityTaskLink",
  inbox_item: "webHistory.entityInboxItem",
  api_token: "webHistory.entityApiToken",
  agent_run: "webHistory.entityAgentRun",
  file: "webHistory.entityFile",
  idea: "webHistory.entityIdea",
  assumption: "webHistory.entityAssumption",
  experiment: "webHistory.entityExperiment",
  evidence: "webHistory.entityEvidence",
  playbook: "webHistory.entityPlaybook",
  idea_vote: "webHistory.entityIdeaVote",
  idea_rating: "webHistory.entityIdeaRating",
  idea_round: "webHistory.entityIdeaRound",
  idea_round_vote: "webHistory.entityIdeaRoundVote",
  idea_comment: "webHistory.entityIdeaComment",
  asset: "webHistory.entityAsset",
  asset_metric: "webHistory.entityAssetMetric",
  portfolio_link: "webHistory.entityPortfolioLink",
  portfolio_suggestion: "webHistory.entityPortfolioSuggestion",
  win: "webHistory.entityWin",
  routine: "webHistory.entityRoutine",
  routine_run: "webHistory.entityRoutineRun",
  invitation: "webHistory.entityInvitation",
  meeting: "webHistory.entityMeeting",
  meeting_proposal: "webHistory.entityMeetingProposal",
  meeting_series: "webHistory.entityMeetingSeries",
  meeting_connection: "webHistory.entityMeetingConnection",
  meeting_setting: "webHistory.entityMeetingSetting",
  client: "webHistory.entityClient",
  time_entry: "webHistory.entityTimeEntry",
  time_week: "webHistory.entityTimeWeek",
  time_settings: "webHistory.entityTimeSettings",
  time_preference: "webHistory.entityTimePreference",
  time_favourite: "webHistory.entityTimeFavourite",
  time_absence: "webHistory.entityTimeAbsence",
  time_runaway_alert: null,
  time_suggestion_dismissal: null,
  worker: "webHistory.entityWorker",
  request: "webHistory.entityRequest",
  request_secret: "webHistory.entityRequestSecret",
  doc_entry: "webHistory.entityDocEntry",
  doc_suggestion: "webHistory.entityDocSuggestion",
  doc_link: null,
  doc_pin: null,
  memory_settings: "webHistory.entityMemorySettings",
  memory_import: "webHistory.entityMemoryImport",
  memory_digest: null,
  memory_upkeep_run: null,
  workspace_area: "webHistory.entitySettings",
  workspace_settings: "webHistory.entitySettings",
  workspace_setting: "webHistory.entityAiSettings",
  ai_tier: "webHistory.entityAiSettings",
  agent_connection: "webHistory.entityAgentConnection",
  push_subscription: "webHistory.entityPushDevice",
  removed_login: "webHistory.entityLogin",
  key_access: "webHistory.keyAKey",
  key_version: "webHistory.keyAKey",
  key_group: "webHistory.keyAKey",
  key_bundle: "webHistory.keyAKey",
  key_lease: "webHistory.keyAKey",
  ssh_registration: "webHistory.keyAKey",
};

/** Operations whose own words below say more than what they touched. */
const spoken = new Set(["inbox.clear", "doc.pin"]);

/** Whether an event tells a person anything; the rest is Zack's bookkeeping. */
export function worthShowing(event: HistoryEvent) {
  if (event.keys || spoken.has(event.op)) return true;
  // Cards and alerts the nightly sweep moves along with its tasks.
  if (event.op === "sweep") return event.entity === "task";
  // Reading a source is one entry: that it was added, not each step after.
  if (event.op === "source.ingest" || event.op === "source.voice")
    return event.entity !== "source" || !event.before;
  return event.entity !== "inbox_item" && entityKey[event.entity] !== null;
}

function changedKeys(before: Snapshot | null, after: Snapshot | null) {
  if (!before || !after) return [];
  return Object.keys(after).filter(
    (key) =>
      key !== "updatedAt" &&
      JSON.stringify(before[key]) !== JSON.stringify(after[key]),
  );
}

/**
 * A one-line summary of an audit event. The server's summaries are English
 * and describe the operation, not the change; this reads the event type and
 * the before/after snapshots instead.
 */
export function describe(
  event: HistoryEvent,
  lookup: Lookup,
  language: Language,
): Description {
  const t = translator(language);
  const quote = (value: unknown) => t("webHistory.quote", { text: str(value) });
  const before = event.before as Snapshot | null;
  const after = event.after as Snapshot | null;
  const row = after ?? before ?? {};
  if (
    event.entity === "agent_connection" &&
    typeof after?.signInName === "string"
  )
    return { text: t("webHistory.signInRenamed", { name: after.signInName }) };
  if (/^(group|access)\./.test(event.op))
    return describeGroups(event.op, before, after, language);

  const taskTarget = (): Description["target"] => {
    const num = typeof row.num === "number" ? row.num : undefined;
    return num ? { to: "task", num } : undefined;
  };
  const ref =
    typeof row.num === "number"
      ? taskId(lookup.task(row.id ?? event.entityId) ?? row.num)
      : t("webHistory.aTask");
  const task = (text: string, detail = str(row.title)): Description => ({
    text,
    detail: detail || undefined,
    target: taskTarget(),
  });
  const viaTask = (id: unknown, text: (ref: string) => string): Description => {
    const linked = lookup.task(id);
    return {
      text: text(linked ? taskId(linked) : t("webHistory.aTaskDative")),
      detail: linked?.title,
      target: linked ? { to: "task", num: linked.num } : undefined,
    };
  };
  const projectRow = (): Project | undefined =>
    lookup.project(row.id) ??
    (typeof row.slug === "string"
      ? ({ slug: row.slug, name: str(row.name) } as Project)
      : undefined);

  /** A stored source has a page of its own (ours). */
  const savedTarget: Target | undefined =
    event.entity === "source" && after && event.entityId
      ? { to: "saved", id: event.entityId }
      : undefined;

  /** What the changed thing is called, and where it belongs. */
  const about = (): Omit<Description, "text"> => {
    const linked = lookup.task(row.taskId);
    const project = lookup.project(row.projectId);
    const idea = lookup.idea?.(row.ideaId);
    const question = (row.question as Snapshot | null)?.question;
    const name =
      str(row.title) ||
      str((row.payload as Snapshot | null)?.title) ||
      str(row.name) ||
      str(row.label) ||
      str(row.handle) ||
      lookup.actor(row.agentId)?.name ||
      [row.sentence, question, row.text, row.body, row.description, row.note]
        .map((text) => excerpt(text, 96, language))
        .find(Boolean);
    return {
      detail: joinDetail(
        name,
        linked && `${taskId(linked)} ${linked.title}`,
        idea && `I-${idea.num} ${idea.title}`,
        project?.name,
      ),
      target: linked
        ? { to: "task", num: linked.num }
        : event.entity === "doc" && typeof row.slug === "string" && after
          ? { to: "doc", slug: row.slug }
          : savedTarget,
    };
  };

  if (event.keys) return describeKey(event, event.keys, lookup, language);
  if (event.chore) {
    const { failed, job, title } = event.chore;
    return {
      text: t(failed ? "webHistory.choreTried" : "webHistory.choreDone"),
      detail: joinDetail(jobLabelKey[job] ? t(jobLabelKey[job]) : job, title),
      target: title ? savedTarget : undefined,
    };
  }
  if (event.entity === "workspace_settings" && "agentRules" in row)
    return {
      text: t(
        row.agentRules ? "agentRules.history" : "agentRules.historyRemoved",
      ),
      detail: str(row.agentRules) || undefined,
    };
  if (event.entity === "workspace_settings" && "tasksNeverExpire" in row)
    return {
      text: t(
        row.tasksNeverExpire ? "taskExpiry.historyOff" : "taskExpiry.historyOn",
      ),
    };
  if (event.entity === "workspace_settings" && "line" in row)
    return { text: t("line.history") };
  if (event.entity === "workspace_settings")
    return { text: t("webHistory.workspaceLanguageChanged") };
  if (
    event.entity === "workspace_area" &&
    typeof row.area === "string" &&
    Object.hasOwn(areaDefinitions, row.area)
  ) {
    const area = t(areaNameKey[row.area as Area]);
    return {
      text: row.enabled
        ? t("webHistory.areaEnabled", { area })
        : t("webHistory.areaDisabled", { area }),
    };
  }

  switch (event.op) {
    case "task.create":
      return task(
        str(row.status) === "draft"
          ? t("webHistory.taskCreateDraft", { ref })
          : t("webHistory.taskCreate", { ref }),
      );
    case "task.status": {
      const next = str(after?.status);
      const statusMessages = {
        done: "webHistory.taskStatusDone",
        doing: "webHistory.taskStatusDoing",
        todo: "webHistory.taskStatusTodo",
        backlog: "webHistory.taskStatusBacklog",
        review: "webHistory.taskStatusReview",
        trash: "webHistory.taskStatusTrash",
        draft: "webHistory.taskStatusDraft",
      } as const;
      const key =
        next in statusMessages
          ? statusMessages[next as keyof typeof statusMessages]
          : "webHistory.taskStatusOther";
      return task(t(key, { ref }));
    }
    // What the owner accepted from a meeting: the task, note or decision,
    // never the meeting (its own records are its owner's).
    case "meeting.accept":
      if (event.entity === "task")
        return task(t("webHistory.meetingAcceptTask", { ref }));
      if (event.entity === "meeting_proposal")
        return { text: t("webHistory.meetingAcceptProposal") };
      return { text: t("webHistory.meetingAcceptOther") };
    case "meeting.file":
      return row.sharedAt
        ? {
            text: t("webHistory.meetingShare"),
            detail: str(row.title),
          }
        : {
            text: t("webHistory.meetingAssignProject"),
            detail: str(row.title),
          };
    case "task.claim":
      return task(t("webHistory.taskClaim", { ref }));
    case "task.release":
      return task(t("desktopHistory.releasedTask", { task: ref }));
    case "task.stand":
      return task(t("webHistory.taskStand", { ref }));
    case "language.set":
      return { text: t("webHistory.languageChanged") };
    case "time.start":
    case "time.stop":
      return {
        text: t("webHistory.timer", {
          change: event.op === "time.start" ? "start" : "stop",
        }),
        ...about(),
      };
    case "time.submit":
    case "time.approve":
    case "time.reject":
    case "time.reopen":
      return {
        text: t("webHistory.timeWeek", {
          change: event.op.slice("time.".length),
          week: longDate(str(row.week), language),
        }),
        detail: lookup.actor(row.actorId)?.name,
      };
    case "idea.comment.edit": {
      const idea = lookup.idea?.(row.ideaId);
      return {
        text: t("webHistory.commentEdited", {
          ref: idea ? `I-${idea.num}` : t("webHistory.entityIdea"),
        }),
        detail: joinDetail(excerpt(row.body, 96, language), idea?.title),
        target: idea ? { to: "idea", num: idea.num } : undefined,
      };
    }
    case "idea.vote":
    case "idea.rate":
    case "idea.comment.add": {
      const idea = lookup.idea?.(row.ideaId);
      const of = idea ? `I-${idea.num}` : t("webHistory.entityIdea");
      return {
        text:
          event.op === "idea.comment.add"
            ? t("webHistory.commentAdd", { ref: of })
            : event.op === "idea.vote"
              ? t("webHistory.ideaVoted", { ref: of })
              : t("webHistory.ideaRated", { ref: of }),
        detail: joinDetail(excerpt(row.body, 96, language), idea?.title),
        target: idea ? { to: "idea", num: idea.num } : undefined,
      };
    }
    case "sweep": {
      const next = str(after?.status);
      const sweepMessages = {
        backlog: "webHistory.sweepBacklog",
        todo: "webHistory.sweepTodo",
        trash: "webHistory.sweepTrash",
      } as const;
      const key =
        next in sweepMessages
          ? sweepMessages[next as keyof typeof sweepMessages]
          : "webHistory.sweepOther";
      return task(t(key, { ref }));
    }
    case "task.update": {
      if (event.entity === "comment") {
        const base = viaTask(row.taskId, (r) =>
          t("webHistory.taskSuggestChange", { ref: r }),
        );
        return {
          ...base,
          detail: joinDetail(excerpt(row.body, 96, language), base.detail),
        };
      }
      const keys = changedKeys(before, after);
      if (keys.includes("priority")) {
        const key = priorityKey[after?.priority as keyof typeof priorityKey];
        return task(
          t("webHistory.taskUpdatePriority", {
            ref,
            value: key ? t(key) : "–",
          }),
        );
      }
      if (keys.includes("weight")) {
        const key = weightKey[after?.weight as keyof typeof weightKey];
        return task(
          t("webHistory.taskUpdateWeight", {
            ref,
            value: key ? t(key) : "–",
          }),
        );
      }
      if (keys.includes("title"))
        return task(t("webHistory.taskUpdateTitle", { ref }));
      if (keys.includes("body"))
        return task(t("webHistory.taskUpdateBody", { ref }));
      if (keys.includes("projectId"))
        return task(t("webHistory.taskUpdateProject", { ref }));
      if (keys.includes("side")) {
        const key = sideKey[after?.side as keyof typeof sideKey];
        return task(
          t("webHistory.taskUpdateSide", {
            ref,
            side: key ? t(key) : t("webHistory.noSide"),
          }),
        );
      }
      if (keys.includes("dueOn"))
        return task(t("webHistory.taskUpdateDue", { ref }));
      if (keys.includes("options"))
        return task(t("webHistory.taskUpdateOptions", { ref }));
      if (keys.includes("customFields"))
        return task(describeValues(t, ref, after?.customFields, language));
      return task(t("webHistory.taskUpdateOther", { ref }));
    }
    case "task.assign": {
      const assignee = lookup.actor(after?.assigneeId);
      return task(
        assignee
          ? t("webHistory.taskAssign", {
              ref,
              who: assignee.kind === "agent" ? assignee.handle : assignee.name,
            })
          : t("webHistory.taskUnassign", { ref }),
      );
    }
    case "todo.plan": {
      const on = str(after?.plannedOn);
      return task(
        on
          ? t("webHistory.todoPlan", { ref, date: longDate(on, language) })
          : t("webHistory.todoUnplan", { ref }),
      );
    }
    case "task.block":
      return task(
        t("webHistory.taskBlock", { ref }),
        joinDetail(excerpt(after?.blocker, 96, language), str(row.title)),
      );
    case "task.unblock":
      return task(t("webHistory.taskUnblock", { ref }));
    case "task.answer":
      return task(
        t("webHistory.taskAnswer", { ref }),
        joinDetail(excerpt(after?.answer, 96, language), str(row.title)),
      );
    case "task.approve":
      return task(
        t(
          before?.status === "backlog"
            ? "webHistory.taskAccepted"
            : "webHistory.taskApprove",
          { ref },
        ),
      );
    case "task.reject":
      return task(
        str(before?.status) === "draft"
          ? t("webHistory.taskRejectDraft", { ref })
          : t("webHistory.taskReturn", { ref }),
      );
    case "task.decline":
      return task(t("webHistory.taskReturn", { ref }));
    case "task.extend":
      return task(t("webHistory.taskExtend", { ref }));
    case "task.restore":
      return task(t("webHistory.taskRestore", { ref }));
    case "task.link":
    case "task.unlink": {
      const from = lookup.task(row.fromId);
      const to = lookup.task(row.toId);
      const a = from ? taskId(from) : t("webHistory.aTask");
      const b = to ? taskId(to) : t("webHistory.anotherTask");
      const removed = event.op === "task.unlink";
      const text =
        row.kind === "blocks"
          ? removed
            ? t("webHistory.taskUnblockLink", { a, b })
            : t("webHistory.taskBlockLink", { a, b })
          : removed
            ? t("webHistory.taskUnlink", { a, b })
            : t("webHistory.taskLink", { a, b });
      return {
        text,
        detail: from && to ? `${from.title} · ${to.title}` : undefined,
        target: from ? { to: "task", num: from.num } : undefined,
      };
    }
    case "comment.edit":
    case "comment.add": {
      const base = viaTask(row.taskId, (r) =>
        t(
          event.op === "comment.edit"
            ? "webHistory.commentEdited"
            : "webHistory.commentAdd",
          { ref: r },
        ),
      );
      return {
        ...base,
        detail: joinDetail(excerpt(row.body, 96, language), base.detail),
      };
    }
    case "suggestion.apply":
      if (
        ["asset", "win", "routine", "portfolio_suggestion"].includes(
          event.entity,
        )
      )
        return {
          text:
            event.entity === "win" && !before
              ? t("webHistory.suggestionApplyWin")
              : t("webHistory.suggestionApplyPortfolio"),
          detail: str(row.title ?? row.sentence),
        };
      return viaTask(row.taskId, (r) =>
        t("webHistory.suggestionApplyTask", { ref: r }),
      );
    case "suggestion.dismiss":
      if (event.entity === "portfolio_suggestion")
        return {
          text: t("webHistory.suggestionDismissPortfolio"),
          detail: str(row.title),
        };
      return viaTask(row.taskId, (r) =>
        t("webHistory.suggestionDismissTask", { ref: r }),
      );
    case "asset.create":
      return { text: t("webHistory.assetCreate"), detail: str(row.title) };
    case "asset.archive":
      return { text: t("webHistory.assetArchive"), detail: str(row.title) };
    case "asset.rate":
      return { text: t("webHistory.assetRate"), detail: str(row.title) };
    case "asset.metric":
      return {
        text: t("webHistory.assetMetric"),
        detail: `${str(row.label)} · ${row.value}`,
      };
    case "asset.update":
    case "win.update":
    case "routine.update": {
      const entity = t(entityKey[event.entity] ?? "webHistory.entityAsset");
      return {
        text:
          event.entity === "portfolio_suggestion"
            ? t("webHistory.portfolioSuggestChange")
            : t("webHistory.entityEdited", { entity }),
        detail: str(row.title ?? row.sentence),
      };
    }
    case "link.add":
      return { text: t("webHistory.linkAdd"), detail: str(row.label) };
    case "link.remove":
      return { text: t("webHistory.linkRemove"), detail: str(row.label) };
    case "win.add":
      return {
        text: t("webHistory.winAdd"),
        detail: str(row.sentence),
      };
    case "win.remove":
      return { text: t("webHistory.winRemove"), detail: str(row.sentence) };
    case "routine.create":
      return { text: t("webHistory.routineCreate"), detail: str(row.title) };
    case "routine.pause":
      return { text: t("webHistory.routinePause"), detail: str(row.title) };
    case "routine.resume":
      return { text: t("webHistory.routineResume"), detail: str(row.title) };
    case "routine.remove":
      return { text: t("webHistory.routineRemove"), detail: str(row.title) };
    case "routine.run":
      return event.entity === "task"
        ? task(t("webHistory.routineRunTask", { ref }))
        : { text: t("webHistory.routineRunSkip") };
    case "run.start":
    case "run.heartbeat":
    case "run.finish":
    case "run.cancel": {
      const id = event.entity === "task" ? row.id : row.taskId;
      const op = event.op;
      const runKey = {
        "run.start": "webHistory.runStart",
        "run.heartbeat": "webHistory.runHeartbeat",
        "run.finish": "webHistory.runFinish",
        "run.cancel": "webHistory.runCancel",
      } as const;
      const base = viaTask(id, (r) => t(runKey[op], { ref: r }));
      const runNote =
        event.op === "run.finish"
          ? (excerpt(after?.evidence, 96, language) ??
            (Array.isArray(after?.bullets)
              ? excerpt(after.bullets[0], 96, language)
              : undefined))
          : undefined;
      return {
        ...base,
        detail: joinDetail(runNote, base.detail),
      };
    }
    case "push.subscribe":
      return { text: t("webHistory.pushSubscribe") };
    case "push.unsubscribe":
      return { text: t("webHistory.pushUnsubscribe") };
    case "inbox.clear":
      return viaTask(row.taskId, (r) => t("webHistory.inboxClear", { ref: r }));
    case "field.group":
    case "field.add":
    case "field.update":
    case "field.archive":
    case "field.restore":
      return describeField(t, event.op, before, after, projectRow());
    case "project.create":
    case "project.update":
    case "project.status":
    case "project.archive": {
      const project = projectRow();
      const name = str(row.name) || project?.name || t("webHistory.aProject");
      const target: Target | undefined = project
        ? { to: "project", slug: project.slug }
        : undefined;
      if (event.op === "project.create")
        return { text: t("webHistory.projectCreate", { name }), target };
      if (event.op === "project.archive")
        return { text: t("webHistory.projectArchive", { name }), target };
      if (event.op === "project.status")
        return {
          text: t("webHistory.projectStatus", { name }),
          detail: str(after?.statusText) || undefined,
          target,
        };
      const keys = changedKeys(before, after);
      if (keys.includes("focus")) {
        const focus = after?.focus as keyof typeof sideKey | undefined;
        return {
          text:
            focus && sideKey[focus]
              ? t("webHistory.projectFocusSet", {
                  name,
                  side: t(sideKey[focus]),
                })
              : t("webHistory.projectFocusClear", { name }),
          target,
        };
      }
      if (keys.includes("name"))
        return {
          text: t("webHistory.projectRename", {
            from: str(before?.name),
            to: name,
          }),
          target,
        };
      return { text: t("webHistory.projectUpdate", { name }), target };
    }
    case "doc.pin":
      return {
        text: after ? t("webHistory.docPin") : t("webHistory.docUnpin"),
      };
    case "timeline.add":
    case "timeline.remove": {
      const project = lookup.project(row.projectId);
      const title = quote(row.title);
      if (row.kind === "feedback" && event.op === "timeline.add")
        return {
          text: `${t("labels.feedback")} · ${title}`,
          detail: str(row.body) || undefined,
        };
      return {
        text:
          event.op === "timeline.add"
            ? project
              ? t("webHistory.timelineAddProject", {
                  title,
                  project: project.name,
                })
              : t("webHistory.timelineAdd", { title })
            : project
              ? t("webHistory.timelineRemoveProject", {
                  title,
                  project: project.name,
                })
              : t("webHistory.timelineRemove", { title }),
        target: project
          ? { to: "project", slug: project.slug, timeline: true }
          : undefined,
      };
    }
    case "draft.save":
    case "draft.publish":
      if (
        event.entity === "idea" ||
        event.entity === "asset" ||
        event.entity === "routine"
      )
        return {
          text: t(
            event.entity === "routine"
              ? "publish.historyRoutine"
              : "publish.historyNotes",
            { title: quote(row.title) },
          ),
          target:
            event.entity === "idea" && typeof row.num === "number"
              ? { to: "idea", num: row.num }
              : undefined,
        };
      if (event.entity === "task")
        return task(t("publish.historyTask", { ref }));
      return {
        text: t("publish.historyPage", { title: quote(row.title) }),
        target:
          typeof row.slug === "string"
            ? { to: "doc", slug: row.slug }
            : undefined,
      };
    case "doc.create":
    case "doc.update":
    case "doc.edit":
    case "doc.move":
    case "doc.archive":
    case "doc.restore": {
      const title = quote(row.title);
      const docKey = {
        "doc.create": "webHistory.docCreate",
        "doc.update": "webHistory.docEdit",
        "doc.edit": "webHistory.docEdit",
        "doc.move": "webHistory.docMove",
        "doc.archive": "webHistory.docArchive",
        "doc.restore": "webHistory.docRestore",
      } as const;
      return {
        text:
          event.op === "doc.move" && typeof row.subpages === "number"
            ? t("groups.historyTreeMoved", { title, count: row.subpages })
            : t(docKey[event.op], { title }),
        target:
          typeof row.slug === "string" && event.op !== "doc.archive"
            ? { to: "doc", slug: row.slug }
            : undefined,
      };
    }
    case "source.ingest":
      if (event.entity === "task")
        return task(t("webHistory.taskCreate", { ref }));
      return {
        text: t("webHistory.sourceIngest", { title: quote(row.title) }),
        target: savedTarget,
      };
    case "source.retry":
      return {
        text: t("webHistory.sourceRetry", { title: quote(row.title) }),
        target: savedTarget,
      };
    case "idea.create":
    case "idea.update":
    case "idea.stage":
    case "idea.decide":
    case "idea.reopen":
    case "idea.archive":
    case "idea.approve":
    case "idea.reject":
    case "idea.promote": {
      const num = typeof row.num === "number" ? row.num : undefined;
      const iRef = num ? `I-${num}` : "";
      const target: Target | undefined = num ? { to: "idea", num } : undefined;
      const ideaKey = {
        "idea.create": "webHistory.ideaCreate",
        "idea.update": "webHistory.ideaUpdate",
        "idea.stage": "webHistory.ideaStage",
        "idea.decide": "webHistory.ideaDecide",
        "idea.reopen": "webHistory.ideaReopen",
        "idea.archive": "webHistory.ideaArchive",
        "idea.approve": "webHistory.ideaApprove",
        "idea.reject": "webHistory.ideaReject",
        "idea.promote": "webHistory.ideaPromote",
      } as const;
      return {
        text: t(ideaKey[event.op], {
          ref: iRef,
          numbered: num ? "yes" : "no",
        }),
        detail: str(row.title) || undefined,
        target,
      };
    }
    case "experiment.create":
    case "experiment.start":
    case "experiment.update":
    case "experiment.conclude": {
      const title = quote(row.title);
      return {
        text:
          event.op === "experiment.start"
            ? t("webHistory.experimentStart", { title })
            : event.op === "experiment.conclude"
              ? t("webHistory.experimentConclude", { title })
              : t("webHistory.experimentEdit", { title }),
        detail: str(row.result) || str(row.hypothesis) || undefined,
      };
    }
    case "evidence.add":
    case "evidence.update":
    case "evidence.remove": {
      const idea = lookup.idea?.(row.ideaId);
      const iRef = idea ? `I-${idea.num}` : undefined;
      const strength =
        row.strength === "einsatz"
          ? t("webHistory.strengthCommitment")
          : t("webHistory.strengthOpinion");
      const source = str(row.sourceLabel).trim();
      const value = str(row.value).trim();
      const snippet = excerpt(row.text, 96, language);
      const verb =
        event.op === "evidence.update"
          ? iRef
            ? t("webHistory.evidenceUpdateFor", { ref: iRef })
            : t("webHistory.evidenceUpdate")
          : event.op === "evidence.remove"
            ? iRef
              ? t("webHistory.evidenceRemoveFor", { ref: iRef })
              : t("webHistory.evidenceRemove")
            : iRef
              ? t("webHistory.evidenceAddFor", { strength, ref: iRef })
              : source
                ? t("webHistory.evidenceAddFrom", {
                    strength,
                    source: quote(source),
                  })
                : t("webHistory.evidenceAdd", { strength });
      return {
        text: verb,
        detail: joinDetail(
          value,
          snippet,
          idea?.title,
          !snippet && iRef ? source : undefined,
        ),
        target: idea ? { to: "idea", num: idea.num } : undefined,
      };
    }
    case "assumption.add": {
      const idea = lookup.idea?.(row.ideaId);
      const iRef = idea ? `I-${idea.num}` : undefined;
      return {
        text: iRef
          ? t("webHistory.assumptionAddFor", { ref: iRef })
          : t("webHistory.assumptionAdd"),
        detail: joinDetail(excerpt(row.statement, 96, language), idea?.title),
        target: idea ? { to: "idea", num: idea.num } : undefined,
      };
    }
    case "actor.provision":
      return { text: t("webHistory.actorProvision") };
    case "actor.mentions":
      return {
        text: t("webAgents.mentionsHistory", { handle: str(row.handle) }),
      };
    case "actor.update":
      return {
        text: t("webHistory.actorUpdate", {
          name: str(row.name) || str(row.handle),
        }),
      };
    case "agent.create":
      return { text: t("webHistory.agentCreate", { handle: str(row.handle) }) };
    case "token.create": {
      const owner = lookup.actor(row.actorId);
      return {
        text: owner
          ? t("webHistory.tokenCreateFor", {
              who: owner.kind === "agent" ? owner.handle : owner.name,
            })
          : t("webHistory.tokenCreate"),
      };
    }
    case "token.revoke":
      return { text: t("webHistory.tokenRevoke", { name: quote(row.name) }) };
    // The address never reaches the history; the invited person's name does.
    case "invite.create":
    case "invite.resend":
    case "invite.withdraw": {
      const name = lookup.actor(row.actorId)?.name;
      return {
        text:
          event.op === "invite.create"
            ? t("webHistory.inviteCreate", {
                who: name ?? t("webHistory.someoneAccusative"),
              })
            : event.op === "invite.resend"
              ? name
                ? t("webHistory.inviteResendTo", { name })
                : t("webHistory.inviteResend")
              : name
                ? t("webHistory.inviteWithdrawTo", { name })
                : t("webHistory.inviteWithdraw"),
      };
    }
    case "history.revert": {
      const original = event.revertsId
        ? lookup.event(event.revertsId)
        : undefined;
      if (!original) return { text: t("webHistory.historyRevert") };
      const inner = describe(original, lookup, language);
      return {
        text: t("webHistory.historyRevert"),
        detail: inner.text.replace(/^hat /, ""),
        target: inner.target,
      };
    }
    default: {
      if (event.entity === "task" && before && after)
        return task(t("webHistory.taskUpdateOther", { ref }));
      const entity = t(entityKey[event.entity] ?? "webHistory.entitySettings");
      return {
        text: t(
          !before
            ? "webHistory.entityCreated"
            : !after
              ? "webHistory.entityRemoved"
              : "webHistory.entityChanged",
          { entity },
        ),
        ...about(),
      };
    }
  }
}

/** What a change looked like before and after, for expanding an entry. */
export type FieldChange = {
  before: string;
  after: string;
  /** A body: clamp both sides to a few lines. */
  long: boolean;
};

/** Fields of `task.update`, in the order `describe` names them. */
const updateFields = [
  "priority",
  "weight",
  "title",
  "body",
  "projectId",
  "dueOn",
] as const;

/**
 * The before/after of the one task field an event is about (title, body,
 * assignee, project, priority, weight, due date, blocker, status). Null for
 * creations and everything else.
 */
export function fieldChange(
  event: HistoryEvent,
  lookup: Pick<Lookup, "actor" | "project">,
  language: Language,
): FieldChange | null {
  const t = translator(language);
  const before = event.before as Snapshot | null;
  const after = event.after as Snapshot | null;
  if (
    (event.entity === "comment" || event.entity === "idea_comment") &&
    before &&
    after &&
    before.body !== after.body
  )
    return { before: str(before.body), after: str(after.body), long: true };
  if (event.entity !== "task" || !before || !after) return null;
  const keys = changedKeys(before, after);
  const byOp: Record<string, string> = {
    "task.status": "status",
    "task.claim": "status",
    "task.approve": "status",
    "task.reject": "status",
    "task.restore": "status",
    sweep: "status",
    "task.assign": "assigneeId",
    "task.decline": "assigneeId",
    "task.block": "blocker",
    "task.unblock": "blocker",
    "todo.plan": "plannedOn",
  };
  const field =
    event.op === "task.update"
      ? updateFields.find((key) => keys.includes(key))
      : byOp[event.op];
  if (!field || !keys.includes(field)) return null;
  const show = (value: unknown): string => {
    switch (field) {
      case "status": {
        const key = statusKey[str(value) as keyof typeof statusKey];
        return key ? t(key) : "–";
      }
      case "priority": {
        const key = priorityKey[str(value) as keyof typeof priorityKey];
        return key ? t(key) : "–";
      }
      case "weight": {
        const key = weightKey[str(value) as keyof typeof weightKey];
        return key ? t(key) : "–";
      }
      case "assigneeId": {
        const actor = lookup.actor(value);
        return actor
          ? actor.kind === "agent"
            ? actor.handle
            : actor.name
          : t("webHistory.fieldNobody");
      }
      case "projectId":
        return lookup.project(value)?.name ?? t("webHistory.fieldNoProject");
      case "dueOn":
        return str(value)
          ? longDate(str(value), language)
          : t("webHistory.fieldNoDate");
      case "plannedOn":
        return str(value)
          ? longDate(str(value), language)
          : t("webHistory.fieldNoDay");
      case "body":
        return str(value).trim() || t("webHistory.fieldNoDescription");
      case "blocker":
        return str(value) || t("webHistory.fieldNoBlocker");
      default:
        return str(value) || "–";
    }
  };
  return {
    before: show(before[field]),
    after: show(after[field]),
    long: field === "body",
  };
}

type KeyFacts = NonNullable<HistoryEvent["keys"]>;

const pgTime = (at: string) =>
  new Date(at.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00"));

/**
 * Key events in words: "approved SPEECH_KEY for @funke until 20:39".
 * Names come from the server's facts about the event, never values.
 */
function describeKey(
  event: HistoryEvent,
  facts: KeyFacts,
  lookup: Lookup,
  language: Language,
): Description {
  const t = translator(language);
  const quote = (value: string) => t("webHistory.quote", { text: value });
  const names = (list: string[]) => {
    if (list.length < 2) return list.join("") || t("webHistory.keyAKey");
    return t("webHistory.listAnd", {
      head: list.slice(0, -1).join(", "),
      tail: list.at(-1) ?? "",
    });
  };
  // A person's own collection is stored as personal-<person id>; a project
  // may still be called personal-abteilung.
  const rest = facts.bundle?.startsWith("personal-")
    ? facts.bundle.slice("personal-".length)
    : null;
  const personal =
    rest &&
    (rest === lookup.me ||
      lookup.actor(rest) ||
      /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(rest))
      ? rest
      : null;
  // The server names keys with their collection (orchard/DATABASE_URL),
  // since two projects may each have a DATABASE_URL.
  const from = (collection: string) =>
    collection !== "personal"
      ? quote(collection)
      : !personal || personal === lookup.me
        ? t("webHistory.keyFromOwn")
        : t("webHistory.keyFromOtherOwn", {
            name: lookup.actor(personal)?.name ?? t("webHistory.someoneDative"),
          });
  const refs = (list: string[]) => {
    const groups = new Map<string, string[]>();
    for (const ref of list) {
      const at = ref.indexOf("/");
      const collection = at < 0 ? "" : ref.slice(0, at);
      groups.set(collection, [
        ...(groups.get(collection) ?? []),
        ref.slice(at + 1),
      ]);
    }
    if (!groups.size) return names([]);
    const parts = [...groups].map(([collection, keys]) =>
      collection
        ? t("webHistory.keyFromCollection", {
            keys: names(keys),
            collection: from(collection),
          })
        : names(keys),
    );
    return parts.reduce((acc, part) =>
      t("webHistory.listAnd", { head: acc, tail: part }),
    );
  };
  const keys = refs(facts.names);
  const bundle = personal
    ? personal === lookup.me
      ? t("webHistory.keyBundleOwn")
      : t("webHistory.keyBundleOtherOwn", {
          name: lookup.actor(personal)?.name ?? t("webHistory.someoneDative"),
        })
    : facts.bundle
      ? quote(facts.bundle)
      : t("webHistory.keyBundleGeneric");
  const to = facts.to ? lookup.actor(facts.to) : undefined;
  const whom = to ? (to.kind === "agent" ? `@${to.handle}` : to.name) : "";
  const subject = (entry: string) => {
    if (entry === "role:member") return t("webHistory.keySubjectMembers");
    if (entry === "role:owner") return t("webHistory.keySubjectOwners");
    if (entry.startsWith("group:"))
      return t("webHistory.keySubjectGroup", { name: entry.slice(6) });
    const person = lookup.actor(entry);
    return person ? person.name : t("webHistory.someoneDative");
  };
  const after = event.after as Snapshot | null;
  const until = facts.until
    ? t("webHistory.keyUntil", {
        time: formatDate(language, pgTime(facts.until), {
          hour: "2-digit",
          minute: "2-digit",
          hourCycle: "h23",
          timeZone: readerZone(),
        }),
      })
    : "";
  const label =
    facts.machine && connectionName(facts.machine, language, facts.named);
  const machine = label
    ? facts.installation === false
      ? t("keyExtensions.reportedMachine", { machine: label })
      : label
    : t("keyExtensions.anyMachine");
  const agent = facts.handle ?? (to?.kind === "agent" ? to.handle : undefined);
  const target =
    agent && facts.machine !== undefined
      ? t("keyExtensions.historyTarget", { agent, machine })
      : whom;
  if (facts.action === "extend" && facts.originId && facts.until && agent)
    return {
      text: t("keyExtensions.historyExtended", {
        origin: facts.originId,
        agent,
        machine,
        until: formatClock(language, pgTime(facts.until)),
      }),
    };
  if (facts.action === "attempt") return { text: t("webHistory.keyAttempt") };
  switch (event.op) {
    case "key.create":
      return { text: t("webHistory.keyCreate", { bundle }) };
    case "key.update":
      return { text: t("webHistory.keyUpdate", { bundle }) };
    case "key.archive":
      return { text: t("webHistory.keyArchive", { bundle }) };
    case "key.set":
      return {
        text:
          typeof after?.version === "number" && after.version > 1
            ? t("webHistory.keySetNew", { keys })
            : t("webHistory.keySet", { keys }),
      };
    case "key.import":
      return { text: t("webHistory.keySet", { keys }) };
    case "key.restore":
      return { text: t("webHistory.keyRestore", { keys }) };
    case "key.erase":
      return { text: t("webHistory.keyErase", { keys }) };
    case "key.move":
      return { text: t("webHistory.keyMove", { keys }) };
    case "key.grant":
      return {
        text: t("webHistory.keyGrant", {
          who:
            facts.granted.map(subject).join(", ") ||
            t("webHistory.someoneDative"),
          bundle,
        }),
      };
    case "key.revoke":
      return {
        text: t("webHistory.keyRevoke", {
          who:
            facts.revoked.map(subject).join(", ") ||
            t("webHistory.someoneDative"),
          bundle,
        }),
      };
    case "key.rule":
      return { text: t("webHistory.keyRule", { bundle }) };
    case "key.group":
      return { text: t("webHistory.keyGroup") };
    case "key.request":
      return {
        text: t("webHistory.keyRequest", { keys }),
        detail:
          facts.until && facts.installation === false ? target : undefined,
      };
    case "key.end":
      return {
        text: target
          ? t("webHistory.keyEndFor", { keys, whom: target })
          : t("webHistory.keyEnd", { keys }),
      };
    case "key.reveal":
      return {
        text:
          facts.action === "copy"
            ? t("webHistory.keyCopy", { keys })
            : t("webHistory.keyReveal", { keys }),
      };
    case "key.fetch":
      return { text: t("webHistory.keyFetch", { keys }) };
    case "key.rewrap":
      return { text: t("webHistory.keyRewrap") };
    case "key.ssh-register":
      return { text: t("webHistory.keySshRegister") };
    case "request.answer": {
      const answered = (event.after ?? {}) as Snapshot;
      const selections = Array.isArray(answered.selections)
        ? answered.selections
        : [];
      if (answered.verdict !== "yes" || !selections.length)
        return {
          text: whom
            ? t("webHistory.keyDeclineFrom", { whom, keys })
            : t("webHistory.keyDecline", { keys }),
        };
      const approved = refs(selections.map(String));
      if (agent && facts.machine !== undefined && facts.until)
        return {
          text: t("keyExtensions.historyReleased", {
            names: approved,
            target,
            until: formatClock(language, pgTime(facts.until)),
          }),
        };
      return {
        text: whom
          ? t("webHistory.keyApproveFor", { refs: approved, whom, until })
          : t("webHistory.keyApprove", { refs: approved, until }),
      };
    }
    case "sweep":
      return {
        text: whom
          ? t("webHistory.keyExpiredFor", { keys, whom })
          : t("webHistory.keyExpired", { keys }),
      };
    default:
      return { text: t("webHistory.keyOther", { keys }) };
  }
}

/** A listener's audit event has the built-in author on the suggestion itself. */
export function historyCredit(event: HistoryEvent, language: Language) {
  if (
    event.op === "doc.upkeep" &&
    event.via === "system" &&
    event.entity === "doc_suggestion" &&
    !event.before &&
    event.actorKind === "agent" &&
    event.actor &&
    event.after?.authorId &&
    event.after.authorId !== event.actorId
  )
    return translator(language)("webAgents.aiWith", { agent: event.actor });
}

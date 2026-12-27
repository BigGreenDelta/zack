import { readdir, realpath } from "node:fs/promises";
import { availableParallelism } from "node:os";
import { basename, join } from "node:path";
import {
  type ListenerAsk,
  type ListenerReply,
  replyData,
} from "@zack/core/line-ask";
import type { LinePick } from "@zack/core/line-model";
import { t } from "@zack/i18n";
import { AgentFailed } from "./line-agents.ts";
import {
  checkTranscript,
  claudeIds,
  sessionId,
  transcript,
} from "./line-history.ts";
import { lineProjects } from "./line-projects.ts";
import {
  cancelQuestions,
  type LineStore,
  newSession,
  ownerAlive,
  type Place,
  type Session,
} from "./line-state.ts";
import { mentionsInbox } from "./line-steps.ts";

type Options = {
  store: LineStore;
  folder: string;
  home: string;
  projects?: string;
  ownSessions?: boolean;
  defaults?: LinePick;
  running: (thread: string) => number;
  busy: (thread: string) => boolean;
};

const gone = { ok: false, reason: "gone" } as const;
const busy = { ok: false, reason: "busy" } as const;
const success = (data: Record<string, unknown>): ListenerReply => ({
  ok: true,
  data,
});
function pageOf<T>(all: T[], requested: number, limit: number) {
  const pages = Math.max(1, Math.ceil(all.length / limit));
  const page = Math.min(requested, pages - 1);
  return { page, pages, items: all.slice(page * limit, (page + 1) * limit) };
}

export function lineSessions(options: Options) {
  const { projects, store, folder: base, home } = options;
  const { data } = store;
  const prefix = `${data.program}:`;
  const codex = data.program === "Codex";
  const terminal =
    !!projects &&
    options.ownSessions !== false &&
    data.program === "Claude Code";
  const folderOf = (session: Session) => session.place?.path ?? base;
  const owns = (id: string) => data.library[prefix + id];
  const active = () => [
    ["", data.session] as const,
    ...Object.entries(data.sessions)
      .filter(([key]) => key.startsWith(prefix))
      .map(([key, value]) => [key.slice(prefix.length), value] as const),
  ];
  const owner = (id: string) =>
    active().find(([, session]) => session.id === id)?.[0];
  const current = (thread: string) =>
    thread ? data.sessions[prefix + thread] : data.session;
  const occupied = (thread: string) =>
    options.busy(thread) ||
    ownerAlive(data.children[current(thread)?.id]) ||
    data.queue.some((m) => (m.thread ?? "") === thread) ||
    data.outbox.some((part) => !!part.file && (part.thread ?? "") === thread);

  // The bot can create a new topic between listing and opening. Remember
  // only where to recheck a displayed id, never its title or transcript.
  const offered = new Map<string, Place | undefined>();

  const tree = lineProjects(store, base, home, projects);
  const { valid } = tree;

  async function folders() {
    const list: Place[] = [];
    if (!projects || (await realpath(projects).catch(() => null)) !== projects)
      return list;
    // The way home is still available if the root can no longer be read.
    const entries = await readdir(projects, { withFileTypes: true }).catch(
      () => [],
    );
    for (const entry of entries) {
      if (
        !entry.isDirectory() ||
        !replyData.folder.safeParse({ name: entry.name }).success
      )
        continue;
      const found = await tree.place(join(projects, entry.name), true);
      if (found) list.push(found);
    }
    return list.sort((a, b) => a.path.localeCompare(b.path));
  }

  function remember(
    session: Session,
    id: string,
    pick?: LinePick,
    external = false,
  ) {
    const at = new Date().toISOString();
    const old = owns(id);
    data.library[prefix + id] = {
      ...old,
      folder: folderOf(session),
      created: old?.created ?? at,
      at,
      ...(external && { terminal: true }),
      // A turn without a choice ran with the default.
      ...(pick && { model: pick.model, effort: pick.effort }),
    };
  }

  function migrate() {
    for (const [, session] of active()) {
      if (session.started && !owns(session.id)) remember(session, session.id);
    }
  }

  async function lookup(path: string, id: string, count = 0, rename?: string) {
    const record = owns(id);
    if (
      !sessionId.test(id) ||
      (record && record.folder !== path) ||
      ((!record || record.terminal) && !terminal)
    )
      return;
    const item = await transcript(path, id, {
      codexCreated: codex ? record?.created : undefined,
      count,
      rename: codex ? undefined : rename,
      named: record?.title,
    });
    if (!item) return;
    return { ...item, id, ...(codex && { at: record.at }) };
  }

  async function list(path: string, ownOnly = false) {
    const ids = new Set<string>();
    for (const [key, record] of Object.entries(data.library)) {
      if (
        key.startsWith(prefix) &&
        record.folder === path &&
        (!ownOnly || !record.terminal)
      )
        ids.add(key.slice(prefix.length));
    }
    if (terminal && !ownOnly)
      for (const id of await claudeIds(path)) ids.add(id);
    const items: { id: string; title: string; at: string }[] = [];
    const remaining = ids.values();
    await Promise.all(
      Array.from(
        { length: Math.min(ids.size, availableParallelism()) },
        async () => {
          for (const id of remaining) {
            const item = await lookup(path, id);
            if (item) items.push({ id, title: item.title, at: item.at });
          }
        },
      ),
    );
    return items.sort(
      (a, b) => b.at.localeCompare(a.at) || a.id.localeCompare(b.id),
    );
  }

  function assign(thread: string, session: Session) {
    const previous = store.session(thread);
    store.keepTotal(previous);
    if (session.place) {
      session.homeId = previous.place
        ? previous.homeId
        : previous.started
          ? previous.id
          : undefined;
    } else if (session.started) {
      // An explicit open can move a conversation while its topic is away.
      for (const [, other] of active())
        if (other.homeId === session.id) delete other.homeId;
    }
    cancelQuestions(data, thread || undefined);
    if (thread) data.sessions[prefix + thread] = session;
    else data.session = session;
  }

  async function change(thread: string, selected?: Place, id?: string) {
    const other = id ? owner(id) : undefined;
    if (
      (id && ownerAlive(data.children[id])) ||
      occupied(thread) ||
      (other !== undefined && occupied(other))
    )
      return busy;
    await store.change(() => {
      if (other !== undefined && other !== thread)
        assign(other, newSession(store.session(other).place));
      if (
        id &&
        other === thread &&
        folderOf(store.session(thread)) === (selected?.path ?? base)
      )
        return;
      const next = id
        ? { id, started: true, place: selected, total: owns(id)?.total }
        : newSession(selected);
      if (id && !owns(id)) remember(next, id, undefined, true);
      assign(thread, next);
    });
  }

  async function ask(request: ListenerAsk): Promise<ListenerReply> {
    const thread = request.thread ?? "";
    // A failed open must not create a session in a new topic.
    const session = current(thread) ?? newSession();
    const path = folderOf(session);
    const folder = basename(path);
    if (request.what === "bind") {
      const selected = await tree.resolve(request.ref);
      if (selected === null) return gone;
      const previous = current(thread);
      if (previous) {
        if (
          previous.place?.path !== selected?.path ||
          previous.place?.stamp !== selected?.stamp
        )
          return busy;
        await store.saved();
      } else {
        if (occupied(thread)) return busy;
        // No await between checking the topic and claiming it. Never adopt
        // another conversation just because it used the same folder.
        await store.change(() => {
          data.sessions[prefix + thread] = newSession(selected);
        });
      }
      return success((await tree.describe([selected]))[0]);
    }
    if (request.what === "projects") {
      const result = await tree.browse(
        session.place,
        request.page,
        request.parent,
      );
      return result ? success(result) : gone;
    }
    if (request.what === "folder" || request.what === "folders") {
      if (!projects) return gone;
      const all = await folders();
      const label = t(data.language, "listener.ownFolder");
      let homeName = label;
      for (let n = 2; all.some((item) => basename(item.path) === homeName); n++)
        homeName = `${label} (${n})`;
      if (request.what === "folders") {
        const items = all.map(({ path: dir }) => ({
          name: basename(dir),
          ...(dir === path && { current: true }),
        }));
        if (session.place) items.unshift({ name: homeName });
        return success(pageOf(items, request.page, 20));
      }
      if (occupied(thread)) return busy;
      if (session.place && request.name === homeName) {
        const id = session.homeId;
        const record = id && owns(id);
        const back =
          id &&
          record &&
          record.folder === base &&
          (!record.terminal || terminal) &&
          owner(id) === undefined
            ? id
            : undefined;
        return (
          (await change(thread, undefined, back)) ?? success({ name: homeName })
        );
      }
      const selected = all.find((item) => basename(item.path) === request.name);
      if (!selected) return gone;
      const choices = await list(selected.path, true);
      if (!(await valid(selected))) return gone;
      // Check ownership after the last await. Two topics can pick together.
      const latest = choices.find(({ id }) => {
        const other = owner(id);
        return (
          (other === undefined || other === thread) &&
          !ownerAlive(data.children[id])
        );
      });
      return (
        (await change(thread, selected, latest?.id)) ??
        success({ name: request.name })
      );
    }
    if (!(await valid(session.place))) return gone;
    if (request.what === "status") {
      const running = options.running(thread);
      const waiting =
        data.queue.filter((m) => (m.thread ?? "") === thread).length - running;
      const item = session.started ? await lookup(path, session.id) : undefined;
      if (session.started && !item && !running) return gone;
      const record = owns(session.id);
      return success({
        folder,
        session: item?.id,
        title:
          session.draft && mentionsInbox(session.draft)
            ? session.id
            : (session.draft ?? item?.title),
        model: record?.model ?? options.defaults?.model,
        effort: record?.effort ?? options.defaults?.effort,
        running: running > 0,
        waiting: Math.max(0, waiting),
      });
    }
    if (request.what === "sessions") {
      const all = await list(path);
      const page = pageOf(all, request.page, 6);
      const items = page.items.map((item) => {
        offered.set(item.id, session.place);
        if (offered.size > 128)
          offered.delete(offered.keys().next().value as string);
        return {
          ...item,
          thread: owner(item.id) || undefined,
          ...(session.id === item.id && { current: true }),
        };
      });
      return success({ ...page, items, total: all.length, folder });
    }
    if (request.what === "rename" && !request.session && !session.started) {
      if (occupied(thread)) return busy;
      await store.change(() => {
        store.session(thread).draft = request.title;
      });
      return success({ title: request.title });
    }
    const id = request.session ?? session.id;
    const selected = offered.has(id) ? offered.get(id) : session.place;
    // A tap may target a brand new topic. Other operations stay local.
    if (
      (selected?.path ?? base) !== path &&
      (request.what !== "open" || session.started || session.place)
    )
      return gone;
    if (!(await valid(selected))) return gone;
    const dir = selected?.path ?? base;
    const other = owner(id);
    if (
      request.what !== "history" &&
      (ownerAlive(data.children[id]) ||
        occupied(thread) ||
        (other !== undefined && occupied(other)))
    )
      return busy;
    const item = await lookup(
      dir,
      id,
      request.what === "history" ? request.count : 0,
      request.what === "rename" ? request.title : undefined,
    );
    if (!item) return gone;
    if (request.what === "history") return success({ messages: item.messages });
    if (request.what === "rename") {
      await store.change(() => {
        if (!owns(id))
          remember({ id, started: true, place: selected }, id, undefined, true);
        owns(id).title = request.title;
        if (other !== undefined) delete store.session(other).draft;
      });
      return success({ id, title: request.title });
    }
    return (
      (await change(thread, selected, id)) ??
      success({ id, title: item.title, folder: basename(dir) })
    );
  }

  async function check(session: Session, verify = false, interrupted = false) {
    const record = owns(session.id);
    if (
      active().some(([, other]) => other !== session && other.id === session.id)
    )
      throw new AgentFailed("listener.notStarted");
    if (!(await valid(session.place)))
      throw new AgentFailed("listener.folderGone");
    if (record && record.folder !== folderOf(session))
      throw new AgentFailed("listener.folderGone");
    if (record?.terminal && !terminal)
      throw new AgentFailed("listener.terminalUnavailable");
    if (session.started && (verify || record?.terminal || session.place)) {
      const state =
        record &&
        (await checkTranscript(
          folderOf(session),
          session.id,
          codex ? record.created : undefined,
        ));
      if (state === "missing") return "missing";
      if (!state) throw new AgentFailed("listener.readFailed");
    }
    // The child may have made the file just before its init was lost.
    if (
      interrupted &&
      !session.started &&
      data.program === "Claude Code" &&
      (await transcript(folderOf(session), session.id))
    ) {
      remember(session, session.id);
      session.started = true;
    }
  }
  async function applyTitle(session: Session) {
    const { id, draft } = session;
    if (!draft || !session.started || !owns(id)) return;
    if (!codex && !(await lookup(folderOf(session), id, 0, draft))) return;
    await store.change(() => {
      if (owns(id)) owns(id).title = draft;
      delete session.draft;
    });
  }

  return {
    ask,
    check,
    valid,
    remember,
    migrate,
    applyTitle,
    clear: () => offered.clear(),
  };
}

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
  claudePath,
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
const lostFolder = { ok: false, reason: "folder" } as const;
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

  // The transcript stays where the conversation began.
  function move(id: string, place?: Place) {
    const record = owns(id);
    if (!record) return;
    const path = place?.path ?? base;
    if (record.folder !== path) record.origin ??= record.folder;
    record.folder = path;
  }

  // Where a conversation belongs, also if that folder is gone (null).
  async function locate(id: string, session: Session) {
    const saved = offered.has(id) ? offered.get(id) : session.place;
    const path = owns(id)?.folder ?? saved?.path ?? base;
    if (path === base) return { path };
    return { path, place: (await tree.find(path)) ?? null };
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
    const item = await transcript(record?.origin ?? path, id, {
      codexCreated: codex ? record?.created : undefined,
      count,
      rename: codex ? undefined : rename,
      named: record?.title,
    });
    if (!item) return;
    return { ...item, id, ...(codex && { at: record.at }) };
  }

  async function list(path: string, ownOnly = false, all = false) {
    const ids = new Set(
      Object.entries(data.library)
        .filter(
          ([key, record]) =>
            key.startsWith(prefix) &&
            (all || record.folder === path) &&
            (!ownOnly || !record.terminal),
        )
        .sort(([, a], [, b]) => b.at.localeCompare(a.at))
        // Other folders have no page of their own to bound them.
        .slice(0, all ? 256 : undefined)
        .map(([key]) => key.slice(prefix.length)),
    );
    if (terminal && !ownOnly)
      for (const id of await claudeIds(path)) ids.add(id);
    const items: { id: string; title: string; at: string }[] = [];
    const remaining = ids.values();
    await Promise.all(
      Array.from(
        { length: Math.min(ids.size, availableParallelism()) },
        async () => {
          for (const id of remaining) {
            const item = await lookup(
              all ? (owns(id)?.folder ?? path) : path,
              id,
            );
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

  async function change(
    thread: string,
    selected?: Place,
    id?: string,
    from = selected?.path ?? base,
  ) {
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
        folderOf(store.session(thread)) === (selected?.path ?? base) &&
        // A folder made anew under the same name needs its new stamp.
        store.session(thread).place?.stamp === selected?.stamp
      )
        return;
      if (id && other === thread) store.keepTotal(store.session(thread));
      const next = id
        ? { id, started: true, place: selected, total: owns(id)?.total }
        : newSession(selected);
      if (id && !owns(id)) {
        remember(next, id, undefined, true);
        owns(id).folder = from;
      }
      if (id) move(id, selected);
      assign(thread, next);
    });
  }

  async function choose(thread: string, session: Session, selected?: Place) {
    if (!selected) {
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
      return change(thread, undefined, back);
    }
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
    return change(thread, selected, latest?.id);
  }

  async function ask(request: ListenerAsk): Promise<ListenerReply> {
    const thread = request.thread ?? "";
    // A failed open must not create a session in a new topic.
    const session = current(thread) ?? newSession();
    const path = folderOf(session);
    const folder = basename(path);
    if (request.what === "bind" || request.what === "project") {
      const selected = await tree.resolve(request.ref);
      if (selected === null) return lostFolder;
      const previous = current(thread);
      const before = previous?.started ? previous.id : undefined;
      if (
        previous &&
        previous.place?.path === selected?.path &&
        previous.place?.stamp === selected?.stamp
      ) {
        await store.saved();
      } else if ((request.what === "bind" && previous) || occupied(thread)) {
        return busy;
      } else if (!thread) {
        const refused = await choose(thread, session, selected);
        if (refused) return refused;
      } else {
        // A topic never adopts a conversation just because it used this folder.
        await store.change(() => {
          const next = previous ?? newSession();
          move(next.id, selected);
          next.place = selected;
          delete next.homeId;
          cancelQuestions(data, thread);
          data.sessions[prefix + thread] = next;
        });
      }
      const [row] = await tree.describe([selected]);
      return success({
        ...row,
        ...(before && current(thread)?.id === before && { kept: true }),
      });
    }
    if (request.what === "projects") {
      const result = await tree.browse(
        session.place,
        request.page,
        request.parent,
      );
      return result ? success(result) : lostFolder;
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
      const selected = all.find((item) => basename(item.path) === request.name);
      if (!selected && !(session.place && request.name === homeName))
        return gone;
      return (
        (await choose(thread, session, selected)) ??
        success({ name: request.name })
      );
    }
    // A session of another folder can still be found and opened from here.
    const anywhere =
      request.all && ["sessions", "open", "history"].includes(request.what);
    if (!anywhere && !(await valid(session.place)))
      return request.all ? lostFolder : gone;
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
      const all = await list(path, false, request.all);
      const page = pageOf(all, request.page, 6);
      const places = await Promise.all(
        page.items.map(async ({ id }) =>
          request.all ? locate(id, session) : { path, place: session.place },
        ),
      );
      const rows = request.all
        ? await tree.describe(places.map(({ place }) => place ?? undefined))
        : [];
      const items = page.items.map((item, index) => {
        const { path: dir, place } = places[index];
        const row = rows[index];
        if (place !== null) offered.set(item.id, place);
        if (offered.size > 128)
          offered.delete(offered.keys().next().value as string);
        return {
          ...item,
          thread: owner(item.id) || undefined,
          ...(place === null
            ? { folder: basename(dir), missing: true }
            : row && { folder: row.name, ref: row.ref, own: row.own }),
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
    const own = request.what === "open" && request.own;
    const found = anywhere ? await locate(id, session) : undefined;
    if (found?.place === null && request.what === "open" && !own)
      return lostFolder;
    const place = found
      ? found.place
      : offered.has(id)
        ? offered.get(id)
        : session.place;
    const selected = own ? undefined : (place ?? undefined);
    // A tap may target a brand new topic. Other operations stay local.
    if (
      !anywhere &&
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
      found?.path ?? dir,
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
      (await change(thread, selected, id, found?.path)) ??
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
    if (
      session.started &&
      (verify || record?.terminal || record?.origin || session.place)
    ) {
      const state =
        record &&
        (await checkTranscript(
          record.origin ?? folderOf(session),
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
  // Claude prefers a same-id file under its new cwd. Name the checked
  // transcript explicitly after a move, even if another copy exists.
  async function resumePath(session: Session) {
    const origin = owns(session.id)?.origin;
    if (codex || !session.started || !origin || origin === folderOf(session))
      return;
    const path = await claudePath(origin, session.id);
    if (!path) throw new AgentFailed("listener.readFailed");
    return path;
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
    resumePath,
    valid,
    remember,
    migrate,
    applyTitle,
    clear: () => offered.clear(),
  };
}

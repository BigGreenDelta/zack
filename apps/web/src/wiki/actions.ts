import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useMemo } from "react";
import { ApiError, errorText, op, opKey, opQuery } from "../lib/api";
import { toast, undoToast } from "../ui/Toast";
import {
  type DocItem,
  freeSlug,
  placeAt,
  type Section,
  subtree,
  type TreeNode,
} from "./model";

export const docsQuery = opQuery("doc.list", { limit: 500 });
export const docQuery = (slug: string) => opQuery("doc.get", { slug });
export const historyQuery = (slug: string) =>
  opQuery("doc.history", { slug, limit: 50 });

/** Where a dragged or keyboard-moved document should land. */
export type Target =
  | { kind: "inside"; parent: TreeNode }
  | { kind: "before" | "after"; sibling: TreeNode; parent: TreeNode | null }
  | { kind: "section"; project: string | null };

/** Where focus goes once a document created here has opened. */
let pendingFocus: { slug: string; target: "title" | "body" } | null = null;
/** For the document page: whether to focus its title or body on open. */
export function takeDocFocus(slug: string) {
  if (pendingFocus?.slug !== slug) return null;
  const { target } = pendingFocus;
  pendingFocus = null;
  return target;
}

let pendingUndo: (() => void) | null = null;
/** The wiki's last undoable action, for the `Z` key while its toast shows. */
export function takeWikiUndo() {
  const undo = pendingUndo;
  pendingUndo = null;
  return undo;
}
function offerUndo(message: string, undo: () => Promise<void>) {
  const run = () => {
    pendingUndo = null;
    void undo();
  };
  pendingUndo = run;
  undoToast(message, run);
  setTimeout(() => {
    if (pendingUndo === run) pendingUndo = null;
  }, 6000);
}

function germanError(error: unknown) {
  if (error instanceof ApiError) {
    if (error.message.startsWith("Move child documents"))
      return "Erst die Unterdokumente verschieben, dann das Projekt wechseln.";
    if (error.message.startsWith("A document cannot be moved under itself"))
      return "Ein Dokument kann nicht unter sich selbst liegen.";
  }
  return errorText(error);
}

/** Every write on the wiki tree, with optimistic list updates and undo. */
export function useWikiActions() {
  const client = useQueryClient();
  const navigate = useNavigate();
  return useMemo(() => {
    const refresh = () =>
      client.invalidateQueries({ queryKey: opKey("doc.list") });
    const patchList = (update: (docs: DocItem[]) => DocItem[]) => {
      const previous = client.getQueryData(docsQuery.queryKey);
      if (previous) client.setQueryData(docsQuery.queryKey, update(previous));
      return () => client.setQueryData(docsQuery.queryKey, previous);
    };

    const create = async ({
      title,
      parent,
      project,
      focus = "body",
    }: {
      title: string;
      parent?: TreeNode | null;
      project?: string | null;
      /** Body: the title was typed already. Title: it is a placeholder. */
      focus?: "title" | "body";
    }) => {
      const docs = client.getQueryData(docsQuery.queryKey) ?? [];
      const taken = new Set(docs.map((doc) => doc.slug));
      const siblings = docs.filter(
        (doc) => doc.parentId === (parent?.id ?? null),
      );
      const sort = Math.max(0, ...siblings.map((doc) => doc.sort + 1024));
      for (let attempt = 0; attempt < 4; attempt++) {
        const slug =
          attempt === 0
            ? freeSlug(title, taken)
            : `${freeSlug(title, taken)}-${Math.random().toString(36).slice(2, 6)}`;
        try {
          const doc = await op("doc.create", {
            slug,
            title,
            bodyMd: "",
            parent: parent?.slug ?? null,
            project: parent ? undefined : (project ?? null),
            sort,
          });
          void client.invalidateQueries({
            queryKey: docQuery(doc.slug).queryKey,
          });
          await refresh();
          pendingFocus = { slug: doc.slug, target: focus };
          await navigate({ to: "/wiki/$slug", params: { slug: doc.slug } });
          return doc;
        } catch (error) {
          // Only a taken slug is worth another try; any other refusal is shown.
          if (
            error instanceof ApiError &&
            error.code === "conflict" &&
            (error.message.startsWith("Wiki slug") ||
              error.message.startsWith("A record already uses"))
          ) {
            taken.add(slug);
            continue;
          }
          toast.error(germanError(error));
          return;
        }
      }
    };

    const move = async (
      node: TreeNode,
      target: Target,
      sections: Section[],
    ) => {
      const docs = client.getQueryData(docsQuery.queryKey) ?? [];
      let parent: TreeNode | null = null;
      let project: string | null;
      let siblings: DocItem[];
      let index: number;
      if (target.kind === "section") {
        project = target.project;
        siblings = (
          sections.find((s) => s.project === project)?.nodes ?? []
        ).filter((n) => n.id !== node.id);
        index = siblings.length;
      } else {
        parent = target.parent;
        project =
          target.kind === "inside"
            ? target.parent.project
            : target.sibling.project;
        const pool = parent
          ? parent.children
          : (sections.find((s) => s.project === project)?.nodes ?? []);
        siblings = pool.filter((n) => n.id !== node.id);
        index =
          target.kind === "inside"
            ? siblings.length
            : siblings.findIndex((n) => n.id === target.sibling.id) +
              (target.kind === "after" ? 1 : 0);
      }
      if (parent && subtree(node).some((n) => n.id === parent?.id)) return;
      const changes = placeAt(siblings, index, node.slug);
      const before = docs.find((doc) => doc.id === node.id);
      const parentId = parent?.id ?? null;
      const restore = patchList((list) =>
        list
          .map((doc) => {
            const change = changes.find((c) => c.slug === doc.slug);
            const moved = doc.id === node.id;
            return change || moved
              ? {
                  ...doc,
                  sort: change?.sort ?? doc.sort,
                  ...(moved ? { parentId, project } : {}),
                }
              : doc;
          })
          .sort((a, b) => a.sort - b.sort || a.title.localeCompare(b.title)),
      );
      try {
        for (const change of changes) {
          const moved = change.slug === node.slug;
          await op("doc.move", {
            slug: change.slug,
            sort: change.sort,
            ...(moved ? { parent: parent?.slug ?? null, project } : {}),
          });
        }
        if (changes.every((c) => c.slug !== node.slug))
          await op("doc.move", {
            slug: node.slug,
            parent: parent?.slug ?? null,
            project,
          });
        if (before)
          offerUndo("Verschoben", async () => {
            const oldParent = docs.find((d) => d.id === before.parentId);
            await op("doc.move", {
              slug: node.slug,
              parent: oldParent?.slug ?? null,
              project: before.project,
              sort: before.sort,
            }).catch((error) => toast.error(germanError(error)));
            await refresh();
          });
      } catch (error) {
        restore();
        toast.error(germanError(error));
      } finally {
        void refresh();
      }
    };

    const archive = async (node: TreeNode, current?: string) => {
      const docs = subtree(node);
      const ids = new Set(docs.map((doc) => doc.id));
      const restore = patchList((list) =>
        list.filter((doc) => !ids.has(doc.id)),
      );
      if (current && docs.some((doc) => doc.slug === current))
        await navigate({ to: "/wiki" });
      try {
        for (const doc of [...docs].reverse())
          await op("doc.archive", { slug: doc.slug });
        offerUndo(
          docs.length > 1
            ? `„${node.title}“ und ${docs.length - 1} Unterdokumente archiviert`
            : `„${node.title}“ archiviert`,
          async () => {
            for (const doc of docs) await op("doc.restore", { slug: doc.slug });
            await refresh();
            toast("Wiederhergestellt.");
          },
        );
      } catch (error) {
        restore();
        toast.error(germanError(error));
      } finally {
        void refresh();
      }
    };

    const setProject = async (slug: string, project: string | null) => {
      try {
        const doc = await op("doc.move", { slug, project, parent: null });
        client.setQueryData(docQuery(slug).queryKey, (prev) =>
          prev ? { ...prev, ...doc } : prev,
        );
        void client.invalidateQueries({ queryKey: docQuery(slug).queryKey });
      } catch (error) {
        toast.error(germanError(error));
      } finally {
        void refresh();
      }
    };

    return { create, move, archive, setProject };
  }, [client, navigate]);
}

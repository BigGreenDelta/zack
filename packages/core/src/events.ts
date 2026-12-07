import {
  eq,
  getTableColumns,
  type InferInsertModel,
  type InferSelectModel,
} from "drizzle-orm";
import type { AnyPgColumn, AnyPgTable } from "drizzle-orm/pg-core";
import type { LiveEvent } from "./contract.ts";
import type { Db } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { conflict } from "./errors.ts";

export class EventBus {
  private listeners = new Set<(event: LiveEvent) => void>();

  subscribe(listener: (event: LiveEvent) => void) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  publish(events: LiveEvent[]) {
    for (const event of events) {
      for (const listener of this.listeners) {
        try {
          listener(event);
        } catch {
          this.listeners.delete(listener);
        }
      }
    }
  }
}

const tables = {
  actor: s.actor,
  api_token: s.apiToken,
  project: s.project,
  task: s.task,
  comment: s.comment,
  inbox_item: s.inboxItem,
  task_link: s.taskLink,
  doc: s.doc,
  doc_version: s.docVersion,
  timeline: s.timelineEntry,
  source: s.source,
  file: s.file,
};
type Entity = keyof typeof tables;
type Insert<E extends Entity> = InferInsertModel<(typeof tables)[E]>;
type Row<E extends Entity> = InferSelectModel<(typeof tables)[E]>;
type Identifiable = AnyPgTable & { id: AnyPgColumn };

const taskStatusFields = [
  "status",
  "plannedOn",
  "expiresAt",
  "doneAt",
  "trashedAt",
  "approvedAt",
  "approvedBy",
];
const bookkeepingFields = new Set(["updatedAt", "updatedBy"]);

function snapshot(entity: Entity, row: s.Snapshot | null) {
  if (!row) return null;
  if (entity === "api_token") {
    const { lastUsedAt: _lastUsedAt, ...rest } = row;
    return rest;
  }
  if (entity === "file") {
    const { data: _data, ...rest } = row;
    return rest;
  }
  return row;
}

export class Audit {
  private changes: s.Change[] = [];
  readonly events: LiveEvent[] = [];
  readonly eventIds: string[] = [];

  constructor(
    private db: Db,
    private identity: Pick<
      typeof s.event.$inferInsert,
      "actorId" | "via" | "at" | "op"
    >,
  ) {}

  async insert<E extends Entity>(
    entity: E,
    values: Insert<E>,
  ): Promise<Row<E>> {
    const table: AnyPgTable = tables[entity];
    const [row] = await this.db
      .insert(table)
      .values({ createdAt: this.identity.at, ...values })
      .returning();
    this.remember(entity, null, row);
    return row as Row<E>;
  }

  async update<E extends Entity>(
    entity: E,
    before: Row<E>,
    values: Partial<Insert<E>>,
  ): Promise<Row<E>> {
    const table: Identifiable = tables[entity];
    const [after] = await this.db
      .update(table)
      .set(values)
      .where(eq(table.id, String(before.id)))
      .returning();
    this.remember(entity, before, after);
    return after as Row<E>;
  }

  async remove<E extends Entity>(entity: E, before: Row<E>) {
    const table: Identifiable = tables[entity];
    await this.db.delete(table).where(eq(table.id, String(before.id)));
    this.remember(entity, before, null);
  }

  private remember(
    entity: Entity,
    before: s.Snapshot | null,
    after: s.Snapshot | null,
  ) {
    this.changes.push({
      entity,
      id: String((after ?? before)?.id),
      before: snapshot(entity, before),
      after: snapshot(entity, after),
    });
  }

  async flush(
    summary: string,
    revertsId?: string,
    primary?: { entity: (typeof s.event.$inferSelect)["entity"]; id: string },
  ) {
    if (!this.changes.length) return;
    const change = primary
      ? this.changes.find(
          (item) => item.entity === primary.entity && item.id === primary.id,
        )
      : this.changes[0];
    if (!change || change.entity === "doc_version")
      throw new Error("Missing primary audit entity.");
    const [record] = await this.db
      .insert(s.event)
      .values({
        ...this.identity,
        entity: change.entity,
        entityId: change.id,
        before: change.before,
        after: change.after,
        changes: this.changes,
        summary,
        revertsId,
      })
      .returning();
    this.eventIds.push(record.id);
    this.events.push({
      entity: record.entity,
      id: record.entityId,
      op: record.op,
      actorId: record.actorId,
    });
    this.changes = [];
    return record;
  }

  async reverse(change: s.Change) {
    const { entity, id, before, after } = change;
    const table: Identifiable = tables[entity];
    const [current] = await this.db
      .select()
      .from(table)
      .where(eq(table.id, id));
    const actual = snapshot(entity, current ?? null);
    const changed = () =>
      conflict(
        "This record changed after the event. Revert newer changes first.",
      );
    if (before && after && actual) {
      const fields = Object.keys(before).filter(
        (key) =>
          !bookkeepingFields.has(key) && !sameSnapshot(before[key], after[key]),
      );
      // A transition can depend on status fields it wrote with the same value.
      const checks = new Set(fields);
      if (entity === "task" && fields.includes("status")) {
        for (const key of taskStatusFields) checks.add(key);
        if (before.status === "backlog" || after.status === "backlog")
          checks.add("dueOn");
      }
      for (const key of checks)
        if (!sameSnapshot(actual[key], after[key])) changed();
      const values = Object.fromEntries(
        fields.map((key) => [key, before[key]]),
      );
      if (entity === "task") values.updatedAt = this.identity.at;
      if (entity === "doc") {
        values.updatedAt = new Date(
          Math.max(
            Date.parse(this.identity.at),
            Date.parse(String(actual.updatedAt)) + 1,
          ),
        ).toISOString();
        values.updatedBy = this.identity.actorId ?? actual.updatedBy;
      }
      if (!Object.keys(values).length) {
        this.remember(entity, actual, actual);
        return;
      }
      const [row] = await this.db
        .update(table)
        .set(values)
        .where(eq(table.id, id))
        .returning();
      this.remember(entity, actual, row);
      return;
    }

    // Compare the entire record when undoing creation or deletion. Fresh
    // bookkeeping from a previous revert does not change the record's content.
    if (!sameSnapshot(withoutBookkeeping(actual), withoutBookkeeping(after)))
      changed();
    if (!before) {
      if (entity === "file") {
        // Keep the bytes available to undo an upload revert without copying them into history.
        const [row] = await this.db
          .update(s.file)
          .set({ deletedAt: this.identity.at })
          .where(eq(s.file.id, id))
          .returning();
        this.remember(entity, actual, row);
      } else {
        await this.db.delete(table).where(eq(table.id, id));
        this.remember(entity, actual, null);
      }
      return;
    }
    const [row] = await this.db
      .insert(table)
      .values(before)
      .returning(getTableColumns(table));
    this.remember(entity, null, row);
  }
}

function withoutBookkeeping(row: s.Snapshot | null) {
  if (!row) return row;
  const { updatedAt: _updatedAt, updatedBy: _updatedBy, ...rest } = row;
  return rest;
}

function sameSnapshot(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (!left || !right || typeof left !== "object" || typeof right !== "object")
    return false;
  const keys = Object.keys(left);
  return (
    keys.length === Object.keys(right).length &&
    keys.every(
      (key) =>
        Object.hasOwn(right, key) &&
        sameSnapshot((left as s.Snapshot)[key], (right as s.Snapshot)[key]),
    )
  );
}

export function publicSnapshot(value: s.Snapshot | null) {
  if (!value) return null;
  const { tokenHash: _tokenHash, text: _sourceText, ...data } = value;
  return data;
}

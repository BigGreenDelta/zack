# Compose Zack operations with Code Mode

Code Mode at `/mcp/code` has three tools. Zack runs the code on its own server, so any MCP client can use them, chat connectors included.

- `search` finds operation names and TypeScript signatures by name or intent.
- `execute` runs an async function body with `await`, `return`, `console.log` and `zack.*` reads. It changes nothing: batch independent reads with `Promise.allSettled`, filter and count, and return only what you need. A write ends the run with the exact `apply` call to send.
- `apply` takes `{ "writes": [{ "op": "task.claim", "input": { "id": "Z-12" } }], "idempotencyKey": "<uuid>" }`: up to 20 writes, run in order. It answers one plain line per write, stops at the first failure and lists what did not run. Use one new key per intended batch; a retry with the same key repeats no creating write.

Plan in `execute`: return the writes, check them, then send that list as `writes` to `apply`. Your person reads each write in plain words instead of code.

The CLI (`zack run file.ts --json`, or `zack run - --json`) and `POST /api/v1/code` also run writes such as `zack.task.update` inside the program; `--dry-run` or `dryRun: true` stops at the first write and shows its input.

A program gets 10 seconds in total, 150 ms of its own CPU time, 64 operation calls and 16 KiB of source; split larger batches. A result over 8 KiB comes back as `{ truncated, totalBytes, count, fields, preview, hint }`: return fewer rows or fields. A CLI or REST run also keeps the full JSON at the returned `file`.

## Raise the priority of up to twenty tasks

Use a reviewed tag so the batch holds only the intended tasks.

```ts code-mode
const tasks = await zack.task.list({ tag: "release-a", status: "todo", limit: 20 });
return tasks.map((task) => ({
  op: "task.update",
  input: { id: `Z-${task.num}`, priority: "high" },
}));
```

## Publish weekly time totals

Set the dates and use an existing report page with one `Wochenstunden: offen` marker. The edit keeps a wiki version.

```ts code-mode
const report = await zack.time.report({
  from: "2026-11-30",
  to: "2026-12-06",
  groupBy: "project",
});
const hours = (report.totals.seconds / 3600).toFixed(1);
return [
  {
    op: "doc.edit",
    input: {
      slug: "wochenbericht",
      old: "Wochenstunden: offen",
      new: `Wochenstunden: ${hours}`,
    },
  },
];
```

## Patch a phrase across matching pages

Review the search scope first and keep the replacement specific. The version timestamp makes a concurrent edit fail instead of being overwritten.

```ts code-mode
const old = "Pilotphase ab Januar";
const matches = await zack.search({ query: "Pilotphase", limit: 10 });
const pages = await Promise.allSettled(
  matches.docs.map((hit) => zack.doc.get({ slug: hit.slug })),
);
const writes: { op: string; input: object }[] = [];
for (const page of pages) {
  if (page.status !== "fulfilled") continue;
  const { slug, updatedAt, bodyMd } = page.value;
  if (bodyMd.split(old).length !== 2) continue;
  writes.push({
    op: "doc.update",
    input: {
      slug,
      expectedUpdatedAt: updatedAt,
      bodyMd: bodyMd.replace(old, "Pilotphase ab Februar"),
    },
  });
}
return writes;
```

If a run fails, check `completed` and the named error before retrying; the returned event IDs let you inspect or revert completed writes through history. If `apply` stops, fix the failed write and send it with the ones that did not run.

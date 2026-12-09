import { Link } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import { useState } from "react";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Input, Textarea } from "../ui/Input";
import { IconLink, IconTrash } from "../ui/icons";
import {
  formString,
  type Node,
  nodeKind,
  type Portfolio,
  usePortfolioWrite,
} from "./model";
import { Field, Select } from "./Parts";

export function ConnectDialog({
  nodes,
  initial,
  fixed,
  close,
}: {
  nodes: Node[];
  initial: { from?: string; to?: string };
  fixed?: boolean;
  close: () => void;
}) {
  const [from, setFrom] = useState(initial.from ?? "");
  const [to, setTo] = useState(initial.to ?? "");
  const { write, busy } = usePortfolioWrite();
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title="Verbinden mit …"
      className="asse-dialog"
    >
      <form
        className="asse-form px-6 pt-4 pb-6"
        onSubmit={async (event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          if (
            await write(
              "link.add",
              {
                from,
                to,
                label: formString(data, "label"),
                note: formString(data, "note"),
              },
              "Verbindung angelegt.",
            )
          )
            close();
        }}
      >
        {!fixed && (
          <Field label="Von">
            <Select
              value={from}
              required
              onChange={(event) => setFrom(event.target.value)}
            >
              <option value="">Ausgang wählen</option>
              {nodes
                .filter(({ id }) => id !== to)
                .map((node) => (
                  <option key={node.id} value={node.id}>
                    {node.title} · {nodeKind[node.kind]}
                  </option>
                ))}
            </Select>
          </Field>
        )}
        <Field label="Mit">
          <Select
            value={to}
            required
            onChange={(event) => setTo(event.target.value)}
          >
            <option value="">Ziel wählen</option>
            {nodes
              .filter(({ id }) => id !== from)
              .map((node) => (
                <option key={node.id} value={node.id}>
                  {node.title} · {nodeKind[node.kind]}
                </option>
              ))}
          </Select>
        </Field>
        <Field label="Verbindung">
          <Input
            name="label"
            placeholder="z. B. öffnet die Tür zu"
            required
            maxLength={fieldLimits.linkLabel}
          />
        </Field>
        <Field label="Notiz">
          <Textarea
            name="note"
            maxLength={fieldLimits.linkNote}
            placeholder="Optional"
          />
        </Field>
        <div className="asse-form-actions">
          <Button variant="ghost" onClick={close}>
            Abbrechen
          </Button>
          <Button
            variant="primary"
            type="submit"
            disabled={busy || !from || !to}
          >
            Verbinden
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function NodeName({
  node,
  open,
}: {
  node?: Node;
  open: (id: string) => void;
}) {
  if (!node) return <span>Archivierter Eintrag</span>;
  if (node.kind === "project")
    return (
      <Link to="/projekte/$slug" params={{ slug: node.id.slice(8) }}>
        {node.title}
      </Link>
    );
  if (node.kind === "idea") return <span>{node.title}</span>;
  return (
    <button type="button" onClick={() => open(node.id.slice(6))}>
      {node.title}
    </button>
  );
}

export function ConnectionList({
  map,
  edges,
  only,
  open,
}: {
  map?: Portfolio;
  edges: Portfolio["edges"];
  only?: string;
  open: (id: string) => void;
}) {
  const { write, busy } = usePortfolioWrite();
  const names = new Map(map?.nodes.map((node) => [node.id, node]));
  return (
    <ul className="asse-connection-list">
      {edges.map((edge) => (
        <li key={edge.id}>
          <span className="asse-connection-icon">
            <IconLink size={16} />
          </span>
          <div>
            {only ? (
              <>
                <span className="asse-relation">
                  {edge.from === only ? "→" : "←"} {edge.label}
                </span>
                <NodeName
                  node={names.get(edge.from === only ? edge.to : edge.from)}
                  open={open}
                />
              </>
            ) : (
              <>
                <NodeName node={names.get(edge.from)} open={open} />
                <span className="asse-relation">↓ {edge.label}</span>
                <NodeName node={names.get(edge.to)} open={open} />
              </>
            )}
            {edge.note && <small>{edge.note}</small>}
          </div>
          <Button
            variant="ghost"
            square
            size="sm"
            className="min-h-10"
            aria-label="Verbindung entfernen"
            icon={<IconTrash size={15} />}
            onClick={() =>
              void write("link.remove", { id: edge.id }, "Verbindung entfernt.")
            }
            disabled={busy}
          />
        </li>
      ))}
    </ul>
  );
}

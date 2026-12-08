import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput, OpName } from "@zack/core";
import { useCallback } from "react";
import { toast } from "sonner";
import { errorText, op, opQuery, opWithEvents } from "../lib/api";

export const ideasListQuery = (input: OpInput<"idea.list"> = {}) =>
  opQuery("idea.list", input);

export const ideaDetailQuery = (id: string | number) =>
  opQuery("idea.get", { id });

export const experimentsListQuery = (input: OpInput<"experiment.list"> = {}) =>
  opQuery("experiment.list", input);

export const playbooksListQuery = (input: OpInput<"playbook.list"> = {}) =>
  opQuery("playbook.list", input);

export const roundStatusQuery = opQuery("idea.round.status", {});

export function useIdeas(input: OpInput<"idea.list"> = {}, enabled = true) {
  return useQuery({ ...ideasListQuery(input), enabled });
}

export function useIdea(id: string | number) {
  return useQuery(ideaDetailQuery(id));
}

export function useExperiments(input: OpInput<"experiment.list"> = {}) {
  return useQuery(experimentsListQuery(input));
}

export function usePlaybooks(input: OpInput<"playbook.list"> = {}) {
  return useQuery(playbooksListQuery(input));
}

export function useRoundStatus() {
  return useQuery({
    ...roundStatusQuery,
    refetchInterval: (query) =>
      query.state.data && !query.state.data.closedAt ? 10_000 : false,
  });
}

export function useIdeaMutations() {
  const client = useQueryClient();

  const invalidate = useCallback(() => {
    void client.invalidateQueries({ queryKey: ["op", "idea.list"] });
    void client.invalidateQueries({ queryKey: ["op", "idea.get"] });
    void client.invalidateQueries({ queryKey: ["op", "idea.round.status"] });
    void client.invalidateQueries({ queryKey: ["op", "experiment.list"] });
    void client.invalidateQueries({ queryKey: ["op", "evidence.list"] });
    void client.invalidateQueries({ queryKey: ["op", "playbook.list"] });
    void client.invalidateQueries({ queryKey: ["op", "task.list"] });
    void client.invalidateQueries({ queryKey: ["op", "project.list"] });
    void client.invalidateQueries({ queryKey: ["op", "inbox.list"] });
  }, [client]);

  const run = useCallback(
    async <N extends OpName>(
      name: N,
      input: OpInput<N>,
      label?: string,
      undoable = false,
    ) => {
      try {
        const res = await opWithEvents(name, input);
        invalidate();
        if (label) {
          const eventId = undoable ? res.events[0] : undefined;
          toast(
            label,
            eventId
              ? {
                  action: {
                    label: "Rückgängig",
                    onClick: () => {
                      void op("history.revert", { id: eventId })
                        .then(() => {
                          invalidate();
                          toast("Rückgängig gemacht");
                        })
                        .catch((err) => toast.error(errorText(err)));
                    },
                  },
                }
              : undefined,
          );
        }
        return res.data;
      } catch (err) {
        toast.error(errorText(err));
        throw err;
      }
    },
    [invalidate],
  );

  return { run, invalidate };
}

import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense } from "react";
import { errorText, opQuery } from "../lib/api";

const RulesEditor = lazy(() => import("./RulesEditor"));
const rulesQuery = opQuery("agent.rules", {});

export function AgentRules() {
  const { data, error } = useQuery(rulesQuery);
  if (error && !data) return <p role="alert">{errorText(error)}</p>;
  return data ? (
    <Suspense fallback={null}>
      <RulesEditor rules={data} />
    </Suspense>
  ) : null;
}

export const backgroundAiHash = "background-ai";

import { createFileRoute } from "@tanstack/react-router";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useTimer } from "../../time/Timer";
import { Button } from "../../ui/Button";

export const Route = createFileRoute("/_app/zeit")({
  head: () => ({ meta: [{ title: "Zeit · Zack" }] }),
  component: Zeit,
});

function Zeit() {
  const timer = useTimer();
  return (
    <PageColumn wide>
      <PageHeader
        title="Zeit"
        actions={
          <Button variant="primary" onClick={timer?.openStart}>
            Timer starten
          </Button>
        }
      />
    </PageColumn>
  );
}

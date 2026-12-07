import { Link } from "@tanstack/react-router";
import { EmptyState } from "../ui/EmptyState";

const linkClass =
  "rounded-control text-meta text-text-2 underline decoration-white/25 underline-offset-2 outline-none hover-fine:decoration-text-2 focus-visible:ring-2 focus-visible:ring-chrome/50";

/** An unknown address inside the app, in the shell. */
export function NotFoundPage() {
  return (
    <EmptyState
      className="min-h-[60vh]"
      action={
        <Link to="/" className={linkClass}>
          Zu Heute
        </Link>
      }
    >
      Diese Seite gibt es nicht.
    </EmptyState>
  );
}

/** An unknown address without the shell (signed out, or outside the app). */
export function BareNotFound() {
  return (
    <main className="flex min-h-dvh items-center justify-center px-4">
      <EmptyState
        action={
          <a href="/" className={linkClass}>
            Zu Zack
          </a>
        }
      >
        Diese Seite gibt es nicht.
      </EmptyState>
    </main>
  );
}

import type { ReactNode } from "react";

/** Drawn like the icons in ui/icons.tsx. */
const Icon = ({ children }: { children: ReactNode }) => (
  <svg
    width={14}
    height={14}
    viewBox="0 0 16 16"
    fill="none"
    stroke="currentColor"
    strokeWidth={1.5}
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
    className="shrink-0"
  >
    {children}
  </svg>
);

/** Closed: only some see it. */
export const IconLock = () => (
  <Icon>
    <rect x="3.2" y="7.2" width="9.6" height="6.4" rx="1.6" />
    <path d="M5.2 7.2V5.2a2.8 2.8 0 0 1 5.6 0v2" />
  </Icon>
);

/** Open: everyone sees it. */
export const IconEye = () => (
  <Icon>
    <path d="M1.6 8S4 3.8 8 3.8 14.4 8 14.4 8 12 12.2 8 12.2 1.6 8 1.6 8z" />
    <circle cx="8" cy="8" r="1.9" />
  </Icon>
);

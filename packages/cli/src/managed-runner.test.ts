import { expect, it, vi } from "vitest";
import { localLeaseEnd } from "./managed-runner.ts";

it("charges elapsed request time to the lease without using wall-clock time", () => {
  const skew = vi.spyOn(Date, "now").mockReturnValue(9_000_000_000);
  try {
    expect(localLeaseEnd(1000, 40_000) - 4600).toBe(34_900);
    expect(localLeaseEnd(1000, 1000) - 2200).toBeLessThan(0);
    skew.mockReturnValue(-9_000_000_000);
    expect(localLeaseEnd(1000, 40_000) - 4600).toBe(34_900);
  } finally {
    skew.mockRestore();
  }
});

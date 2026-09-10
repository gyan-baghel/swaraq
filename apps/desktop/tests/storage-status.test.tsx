import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import StorageStatus from "../src/components/StorageStatus";
const retry = vi.hoisted(() => vi.fn());
vi.mock("../src/app/AppProvider", () => ({
  useApp: () => ({
    storage: {
      settings: { holdKey: "right-ctrl" },
      error: "disk full",
      retry,
      snapshot: { ready: true, persistence: "unsaved", warnings: [] },
    },
    history: {
      error: null,
      snapshot: { ready: true, persistence: "saved", warnings: [] },
    },
  }),
}));
afterEach(cleanup);
it("shows unsaved status with a working retry action", () => {
  render(<StorageStatus />);
  expect(screen.getByRole("alert").textContent).toContain("disk full");
  expect(screen.getByRole("alert").textContent).toContain(
    "not been fully saved",
  );
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(retry).toHaveBeenCalledOnce();
});

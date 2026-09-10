import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Hud from "../src/components/Hud";

vi.mock("../src/hooks/useSession", async () => {
  const { IDLE_SESSION } = await import("../src/types/dictation");
  return {
    useSession: () => ({ snapshot: IDLE_SESSION }),
    useAudioLevel: () => 0,
  };
});

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem("swaraq-appearance", "light");
  vi.stubGlobal(
    "matchMedia",
    vi.fn(() => ({
      matches: false,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  document.documentElement.classList.remove("dark");
  vi.unstubAllGlobals();
});

// Remove .fails when the shared appearance subscription is implemented.
it.fails(
  "updates an idle HUD after another window changes appearance",
  async () => {
    render(<Hud />);
    expect(document.documentElement.classList.contains("dark")).toBe(false);
    await act(async () => {
      localStorage.setItem("swaraq-appearance", "dark");
      window.dispatchEvent(
        new StorageEvent("storage", {
          key: "swaraq-appearance",
          oldValue: "light",
          newValue: "dark",
        }),
      );
    });
    expect(document.documentElement.classList.contains("dark")).toBe(true);
  },
);

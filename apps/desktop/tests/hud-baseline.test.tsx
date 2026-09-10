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

const backend = vi.hoisted(() => ({
  callback: null as ((value: unknown) => void) | null,
}));
vi.mock("../src/services/settings", async () => {
  const { DEFAULT_SETTINGS } = await import("../src/types");
  return {
    settingsTransport: {
      snapshot: async () => ({
        value: { ...DEFAULT_SETTINGS, appearance: "light" },
        revision: 1,
        ready: true,
        persistence: "saved",
        error: null,
        warnings: [],
      }),
      subscribe: async (callback: typeof backend.callback) => {
        backend.callback = callback;
        return () => {
          backend.callback = null;
        };
      },
    },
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

it("updates an idle HUD after another window changes appearance", async () => {
  render(<Hud />);
  expect(document.documentElement.classList.contains("dark")).toBe(false);
  await act(async () => {
    const { DEFAULT_SETTINGS } = await import("../src/types");
    backend.callback?.({
      value: { ...DEFAULT_SETTINGS, appearance: "dark" },
      revision: 2,
      ready: true,
      persistence: "saved",
      error: null,
      warnings: [],
    });
  });
  expect(document.documentElement.classList.contains("dark")).toBe(true);
});

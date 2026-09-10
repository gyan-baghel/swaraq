import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useSettings } from "../src/hooks/useSettings";
import { DEFAULT_SETTINGS } from "../src/types";
import type { Settings } from "../src/services/settings";
import type { StorageSnapshot } from "../src/services/storage";

const native = vi.hoisted(() => ({
  snapshot: vi.fn(),
  update: vi.fn(),
  reset: vi.fn(),
  retry: vi.fn(),
  importAppearance: vi.fn(),
}));
const snapshot = (revision = 1): StorageSnapshot<Settings> => ({
  value: { ...DEFAULT_SETTINGS, appearance: "system" },
  revision,
  ready: true,
  persistence: "saved",
  error: null,
  warnings: [],
  appliedHoldKey: "right-ctrl",
  applicationError: null,
});
vi.mock("../src/services/settings", () => ({
  settingsTransport: {
    snapshot: native.snapshot,
    subscribe: async () => () => {},
  },
  settingsUpdate: native.update,
  settingsReset: native.reset,
  settingsRetry: native.retry,
  importAppearance: native.importAppearance,
}));
const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
beforeEach(() => {
  vi.resetAllMocks();
  native.snapshot.mockResolvedValue(snapshot());
});
afterEach(cleanup);

it("keeps an accepted unsaved setting active and retries persistence", async () => {
  const updated = {
    ...snapshot(2),
    value: { ...snapshot().value, language: "fr" },
  };
  native.update.mockResolvedValue({
    ...updated,
    persistence: "unsaved",
    error: { message: "disk full" },
  });
  native.retry.mockResolvedValue({ ...updated, revision: 3 });
  const { result } = renderHook(useSettings);
  await act(flush);
  await act(async () => {
    expect(await result.current.update({ language: "fr" })).toBe(false);
  });
  expect(result.current.ready).toBe(true);
  expect(result.current.settings.language).toBe("fr");
  expect(result.current.error).toBe("disk full");
  await act(async () => {
    await result.current.retry();
  });
  expect(native.retry).toHaveBeenCalledWith("save");
  expect(result.current.error).toBeNull();
  expect(native.update).toHaveBeenCalledOnce();
});
it("blocks readiness after load failure and retries loading", async () => {
  native.snapshot.mockResolvedValue({
    ...snapshot(),
    ready: false,
    persistence: "error",
    error: { message: "Unreadable settings" },
  });
  native.retry.mockResolvedValue(snapshot(2));
  const { result } = renderHook(useSettings);
  await act(flush);
  expect(result.current.ready).toBe(false);
  await act(async () => {
    await result.current.retry();
  });
  expect(native.retry).toHaveBeenCalledWith("load");
  expect(result.current.ready).toBe(true);
});
it("reports validation rejection without changing displayed settings", async () => {
  native.update.mockRejectedValue({
    message: "Invalid setting: historyEnabled",
  });
  const { result } = renderHook(useSettings);
  await act(flush);
  await act(async () => {
    expect(await result.current.update({ historyEnabled: true })).toBe(false);
  });
  expect(result.current.settings.historyEnabled).toBe(false);
  expect(result.current.error).toContain("Invalid setting");
});
it("routes reset through Rust and displays native application failures", async () => {
  native.reset.mockResolvedValue({
    ...snapshot(2),
    applicationError: { message: "Shortcut unavailable" },
    appliedHoldKey: "right-alt",
  });
  native.retry.mockResolvedValue(snapshot(3));
  const { result } = renderHook(useSettings);
  await act(flush);
  await act(async () => {
    await result.current.reset();
  });
  expect(native.reset).toHaveBeenCalledOnce();
  expect(result.current.snapshot.appliedHoldKey).toBe("right-alt");
  expect(result.current.error).toBe("Shortcut unavailable");
  await act(async () => {
    await result.current.retry();
  });
  expect(native.retry).toHaveBeenCalledWith("apply");
});

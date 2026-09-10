import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useHistory } from "../src/hooks/useHistory";
import { DEFAULT_SETTINGS, type HistoryEntry } from "../src/types";
import type { StorageSnapshot } from "../src/services/storage";

const native = vi.hoisted(() => ({
  upsert: vi.fn(),
  remove: vi.fn(),
  retry: vi.fn(),
  callback: null as ((s: StorageSnapshot<HistoryEntry[]>) => void) | null,
}));
const snapshot = (
  value: HistoryEntry[] = [],
  revision = 1,
): StorageSnapshot<HistoryEntry[]> => ({
  value,
  revision,
  ready: true,
  persistence: "saved",
  error: null,
  warnings: [],
  applicationError: null,
  appliedHoldKey: null,
});
vi.mock("../src/services/history", () => ({
  historyTransport: {
    snapshot: async () => snapshot(),
    subscribe: async (callback: typeof native.callback) => {
      native.callback = callback;
      return () => {
        native.callback = null;
      };
    },
  },
  historyUpsert: native.upsert,
  historyDelete: native.remove,
  historyRetry: native.retry,
}));
const settings = { ...DEFAULT_SETTINGS, historyEnabled: true };
const entry: HistoryEntry = {
  id: "a",
  text: "hello",
  createdAt: "2026-09-10T00:00:00Z",
  modelId: settings.model,
  language: "auto",
};
const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
beforeEach(() => vi.resetAllMocks());
afterEach(cleanup);

describe("backend history adapter", () => {
  it("waits for the backend to acknowledge persistence", async () => {
    let finish!: (s: unknown) => void;
    native.upsert.mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    let pending!: Promise<string>;
    let complete = false;
    await act(async () => {
      pending = result.current.add("hello", "a", settings, "insertion-failed");
      void pending.then(() => {
        complete = true;
      });
      await flush();
    });
    expect(complete).toBe(false);
    expect(native.upsert).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "a",
        outcome: "insertion-failed",
        modelId: settings.model,
      }),
    );
    await act(async () => {
      finish({ ...snapshot([entry], 2), status: "saved" });
      expect(await pending).toBe("saved");
    });
    expect(result.current.entries).toEqual([entry]);
  });
  it("retains unsaved entries and retries storage without adding again", async () => {
    native.upsert.mockResolvedValue({
      ...snapshot([entry], 2),
      persistence: "unsaved",
      status: "failed",
      error: { message: "disk full" },
    });
    native.retry.mockResolvedValue(snapshot([entry], 3));
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    await act(async () => {
      await expect(result.current.add("hello", "a")).rejects.toThrow(
        "disk full",
      );
    });
    expect(result.current.entries).toEqual([entry]);
    expect(result.current.error).toBe("disk full");
    await act(async () => {
      await result.current.retry();
    });
    expect(native.upsert).toHaveBeenCalledTimes(1);
    expect(native.retry).toHaveBeenCalledWith("save");
    expect(result.current.error).toBeNull();
  });
  it("honours authoritative disabled history even with stale enabled UI settings", async () => {
    native.upsert.mockResolvedValue({ ...snapshot(), status: "not-requested" });
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    await act(async () => {
      expect(await result.current.add("hello", "a")).toBe("not-requested");
    });
  });
  it("displays failed clear and retries the latest backend state", async () => {
    native.remove.mockResolvedValue({
      ...snapshot([], 2),
      persistence: "unsaved",
      error: { message: "clear not saved" },
    });
    native.retry.mockResolvedValue(snapshot([], 3));
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    await act(async () => {
      result.current.clear();
      await flush();
    });
    expect(native.remove).toHaveBeenCalledWith(null);
    expect(result.current.error).toBe("clear not saved");
    await act(async () => {
      await result.current.retry();
    });
    expect(native.remove).toHaveBeenCalledTimes(1);
    expect(result.current.error).toBeNull();
  });
});

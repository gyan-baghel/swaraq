import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useHistory } from "../src/hooks/useHistory";
import { DEFAULT_SETTINGS } from "../src/types";

const storage = vi.hoisted(() => ({
  get: vi.fn(),
  set: vi.fn(),
  save: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-store", () => ({
  load: vi.fn(async () => storage),
}));
const settings = { ...DEFAULT_SETTINGS, historyEnabled: true };
const flush = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};
beforeEach(() => {
  vi.clearAllMocks();
  storage.get.mockResolvedValue([]);
  storage.set.mockResolvedValue(undefined);
  storage.save.mockResolvedValue(undefined);
});
afterEach(cleanup);

describe("history finalization", () => {
  it("does not report saved before explicit persistence completes", async () => {
    let save!: () => void;
    storage.save.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          save = resolve;
        }),
    );
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    let adding!: Promise<string>;
    let complete = false;
    await act(async () => {
      adding = result.current.add("hello", "a");
      void adding.then(() => {
        complete = true;
      });
      await flush();
    });
    expect(complete).toBe(false);
    await act(async () => {
      save();
      expect(await adding).toBe("saved");
    });
    expect(complete).toBe(true);
  });
  it("rejects failed saves while preserving the in-memory result", async () => {
    storage.save.mockRejectedValue(new Error("disk full"));
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    await act(async () => {
      await expect(result.current.add("hello", "a")).rejects.toThrow(
        "disk full",
      );
    });
    expect(result.current.entries[0].text).toBe("hello");
    expect(result.current.error).toContain("disk full");
  });
  it("serializes clear after a pending addition so the record cannot reappear", async () => {
    let save!: () => void;
    storage.save.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          save = resolve;
        }),
    );
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    let adding!: Promise<string>;
    await act(async () => {
      adding = result.current.add("hello", "a");
      await flush();
      result.current.clear();
    });
    await act(async () => {
      save();
      await adding;
      await flush();
    });
    expect(result.current.entries).toEqual([]);
    expect(storage.set).toHaveBeenLastCalledWith("entries", []);
  });
  it("deduplicates session IDs and respects disabled history", async () => {
    const { result, rerender } = renderHook(
      ({ enabled }) => useHistory({ ...settings, historyEnabled: enabled }),
      { initialProps: { enabled: true } },
    );
    await act(flush);
    await act(async () => {
      await result.current.add("hello", "a");
      await result.current.add("hello", "a");
    });
    expect(result.current.entries).toHaveLength(1);
    rerender({ enabled: false });
    storage.set.mockClear();
    await act(async () => {
      expect(await result.current.add("other", "b")).toBe("not-requested");
    });
    expect(storage.set).not.toHaveBeenCalled();
  });
  it("waits for initial history before applying additions", async () => {
    let loaded!: (value: unknown) => void;
    storage.get.mockImplementation(
      () =>
        new Promise((resolve) => {
          loaded = resolve;
        }),
    );
    const { result } = renderHook(() => useHistory(settings));
    await act(flush);
    let adding!: Promise<string>;
    await act(async () => {
      adding = result.current.add("new", "new");
      await flush();
    });
    expect(storage.set).not.toHaveBeenCalled();
    await act(async () => {
      loaded([
        {
          id: "old",
          text: "old",
          createdAt: new Date().toISOString(),
          modelId: "m",
          language: "auto",
        },
      ]);
      await adding;
    });
    expect(result.current.entries.map((entry) => entry.id)).toEqual([
      "new",
      "old",
    ]);
  });
});

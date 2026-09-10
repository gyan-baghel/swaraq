import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useStorage } from "../src/hooks/useStorage";
import type { StorageSnapshot } from "../src/services/storage";
const snapshot = (revision: number): StorageSnapshot<number> => ({
  value: revision,
  revision,
  ready: true,
  persistence: "saved",
  error: null,
  warnings: [],
  appliedHoldKey: null,
  applicationError: null,
});
const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
afterEach(cleanup);
it("subscribes before hydration and rejects older query and command replies", async () => {
  let callback!: (s: StorageSnapshot<number>) => void;
  let resolve!: (s: StorageSnapshot<number>) => void;
  const transport = {
    snapshot: vi.fn(
      () =>
        new Promise<StorageSnapshot<number>>((r) => {
          resolve = r;
        }),
    ),
    subscribe: vi.fn(async (cb: typeof callback) => {
      callback = cb;
      return vi.fn();
    }),
  };
  const { result } = renderHook(() => useStorage(transport, 0));
  await act(flush);
  expect(transport.subscribe.mock.invocationCallOrder[0]).toBeLessThan(
    transport.snapshot.mock.invocationCallOrder[0],
  );
  await act(async () => {
    callback(snapshot(4));
    resolve(snapshot(2));
    await flush();
  });
  expect(result.current.snapshot.value).toBe(4);
  await act(async () => {
    await result.current.perform(async () => snapshot(3));
  });
  expect(result.current.snapshot.value).toBe(4);
});
it("cleans up listener registrations that resolve after unmount", async () => {
  let resolve!: (off: () => void) => void;
  const off = vi.fn();
  const transport = {
    snapshot: vi.fn(async () => snapshot(1)),
    subscribe: () =>
      new Promise<() => void>((r) => {
        resolve = r;
      }),
  };
  const { unmount } = renderHook(() => useStorage(transport, 0));
  unmount();
  await act(async () => {
    resolve(off);
    await flush();
  });
  expect(off).toHaveBeenCalledOnce();
  expect(transport.snapshot).not.toHaveBeenCalled();
});
it("surfaces subscription failures and supports reconnect", async () => {
  const transport = {
    snapshot: vi.fn(async () => snapshot(1)),
    subscribe: vi
      .fn()
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValue(vi.fn()),
  };
  const { result } = renderHook(() => useStorage(transport, 0));
  await act(flush);
  expect(result.current.error).toBe("offline");
  await act(async () => {
    result.current.reconnect();
    await flush();
  });
  expect(result.current.snapshot.ready).toBe(true);
  expect(result.current.error).toBeNull();
});

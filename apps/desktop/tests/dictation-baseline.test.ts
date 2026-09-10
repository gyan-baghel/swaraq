import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useDictation } from "../src/hooks/useDictation";
import { IDLE_SESSION, type SessionSnapshot } from "../src/types/dictation";
import { createSessionStore } from "../src/lib/sessionStore";
const native = vi.hoisted(() => ({
  start: vi.fn(),
  stop: vi.fn(),
  cancel: vi.fn(),
  copy: vi.fn(),
  retry: vi.fn(),
  state: null as ((s: SessionSnapshot) => void) | null,
  snapshot: null as SessionSnapshot | null,
  store: null as ReturnType<typeof createSessionStore> | null,
}));
vi.mock("../src/services/dictation", () => ({
  dictationStart: native.start,
  dictationStop: native.stop,
  dictationCancel: native.cancel,
  dictationCopy: native.copy,
  retryInsertion: native.retry,
}));
vi.mock("../src/hooks/useSession", async () => {
  const { useSyncExternalStore } = await import("react");
  const sessionStore = {
    subscribe: (fn: () => void) => native.store!.subscribe(fn),
    get: () => native.store!.get(),
    accept: (s: SessionSnapshot) => native.store!.accept(s),
  };
  return {
    sessionStore,
    useSession: () =>
      useSyncExternalStore(sessionStore.subscribe, sessionStore.get),
  };
});
const publish = (patch: Partial<SessionSnapshot>) => {
  native.snapshot = {
    ...native.snapshot!,
    ...patch,
    revision: native.snapshot!.revision + 1,
  };
  native.state?.(native.snapshot);
  return native.snapshot;
};
const flush = async () => {
  for (let i = 0; i < 15; i++) await Promise.resolve();
};
beforeEach(() => {
  vi.clearAllMocks();
  native.snapshot = IDLE_SESSION;
  native.store = createSessionStore({
    snapshot: async () => native.snapshot!,
    state: async (callback) => {
      native.state = callback;
      return () => {
        native.state = null;
      };
    },
    audio: async () => () => {},
  });
  native.start.mockImplementation(async (id, mode) =>
    publish({ sessionId: id, mode, phase: "starting" }),
  );
  native.stop.mockImplementation(async () =>
    publish({ phase: "transcribing" }),
  );
  native.cancel.mockImplementation(async () =>
    publish({ phase: "transcribing" }),
  );
});
afterEach(cleanup);
it("sends only session identity and mode; completion remains backend-owned", async () => {
  const { result } = renderHook(() => useDictation());
  await act(flush);
  await act(() => result.current.toggle({ insert: false }));
  expect(native.start).toHaveBeenCalledWith(expect.any(String), "scratchpad");
  await act(async () => {
    publish({ phase: "listening" });
  });
  await act(() => result.current.toggle());
  expect(native.stop).toHaveBeenCalledOnce();
  expect(result.current.snapshot.phase).toBe("transcribing");
  await act(async () => {
    publish({
      finalText: "Canonical result",
      phase: "completed",
      outcome: "scratchpad-ready",
    });
  });
  expect(result.current.lastTranscript).toBe("Canonical result");
});
it("does not cancel or replay work when the main view unmounts and reconnects", async () => {
  const first = renderHook(() => useDictation());
  await act(flush);
  await act(() => first.result.current.toggle());
  first.unmount();
  publish({ phase: "completed", outcome: "inserted", finalText: "Retained" });
  const next = renderHook(() => useDictation());
  await act(flush);
  expect(next.result.current.lastTranscript).toBe("Retained");
  expect(native.start).toHaveBeenCalledOnce();
  expect(native.cancel).not.toHaveBeenCalled();
});
it("renders partials without sending insertion or finalization commands", async () => {
  const { result } = renderHook(() => useDictation());
  await act(flush);
  await act(async () => {
    publish({
      sessionId: "native-1",
      phase: "listening",
      partialText: "tentative",
    });
  });
  expect(result.current.snapshot.partialText).toBe("tentative");
  expect(native.start).not.toHaveBeenCalled();
  expect(native.stop).not.toHaveBeenCalled();
});
it("blocks starts until settings are loaded and supports cancelling startup", async () => {
  const { result, rerender } = renderHook(({ ready }) => useDictation(ready), {
    initialProps: { ready: false },
  });
  await act(flush);
  await act(() => result.current.toggle());
  expect(native.start).not.toHaveBeenCalled();
  rerender({ ready: true });
  await act(() => result.current.toggle());
  await act(() => result.current.cancel());
  expect(native.cancel).toHaveBeenCalledWith(native.snapshot!.sessionId);
});
it("retains text and surfaces structured errors; retries only on explicit action", async () => {
  const { result } = renderHook(() => useDictation());
  await act(flush);
  await act(async () => {
    publish({
      sessionId: "a",
      phase: "error",
      finalText: "Keep me",
      outcome: "insertion-failed",
      error: { code: "insertion_failed", message: "Permission denied" },
    });
  });
  expect(result.current.error).toBe("Permission denied");
  expect(result.current.lastTranscript).toBe("Keep me");
  expect(native.retry).not.toHaveBeenCalled();
  native.retry.mockResolvedValue({
    ...native.snapshot!,
    phase: "inserting",
    revision: native.snapshot!.revision + 1,
  });
  await act(() => result.current.retry());
  expect(native.retry).toHaveBeenCalledWith("a");
  await act(() => result.current.copy(true));
  expect(native.copy).toHaveBeenCalledWith("a", true);
});

import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useDictation } from "../src/hooks/useDictation";
import { DEFAULT_SETTINGS } from "../src/types";
import { IDLE_SESSION, type SessionSnapshot } from "../src/types/dictation";
import { createSessionStore } from "../src/lib/sessionStore";

const native = vi.hoisted(() => ({
  listeners: new Map<string, () => void>(),
  start: vi.fn(),
  stop: vi.fn(),
  cancel: vi.fn(),
  insert: vi.fn(),
  prepare: vi.fn(),
  insertion: vi.fn(),
  history: vi.fn(),
  hide: vi.fn(),
  show: vi.fn(),
  snapshot: null as SessionSnapshot | null,
  state: null as ((value: SessionSnapshot) => void) | null,
  store: null as ReturnType<typeof createSessionStore> | null,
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
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, callback: () => void) => {
    native.listeners.set(name, callback);
    return () => native.listeners.delete(name);
  }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  currentMonitor: vi.fn(async () => null),
  primaryMonitor: vi.fn(async () => null),
  PhysicalPosition: class {},
  Window: {
    getByLabel: vi.fn(async () => ({
      hide: native.hide,
      show: native.show,
      setIgnoreCursorEvents: vi.fn(async () => {}),
    })),
  },
}));
vi.mock("../src/services/insertion", () => ({
  textInsertion: { insert: native.insert },
}));
vi.mock("../src/services/dictation", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/services/dictation")>()),
  dictationStart: native.start,
  dictationStop: native.stop,
  dictationCancel: native.cancel,
  prepareResult: native.prepare,
  reportInsertion: native.insertion,
  reportHistory: native.history,
}));
function publish(patch: Partial<SessionSnapshot>) {
  native.snapshot = {
    ...native.snapshot!,
    ...patch,
    revision: native.snapshot!.revision + 1,
  };
  native.state?.(native.snapshot);
  return native.snapshot;
}
const flush = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};
const enabledSettings = { ...DEFAULT_SETTINGS, historyEnabled: true };
async function mount(
  settings = enabledSettings,
  history = vi.fn(async (): Promise<"saved" | "not-requested"> => "saved"),
) {
  const hook = renderHook(() => useDictation(settings, history));
  await act(flush);
  return { ...hook, history };
}
beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  native.listeners.clear();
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
    publish({ ...IDLE_SESSION, sessionId: id, mode, phase: "listening" }),
  );
  native.stop.mockImplementation(async () => {
    publish({ phase: "transcribing", finalText: "  hello world  " });
    return "  hello world  ";
  });
  native.cancel.mockImplementation(async () =>
    publish({ phase: "cancelled", outcome: "cancelled" }),
  );
  native.prepare.mockImplementation(async (_id, text) =>
    publish({
      finalText: text,
      partialText: "",
      phase:
        !text || native.snapshot!.mode === "scratchpad"
          ? "completed"
          : "inserting",
      outcome: !text
        ? "no-speech"
        : native.snapshot!.mode === "scratchpad"
          ? "scratchpad-ready"
          : null,
    }),
  );
  native.insertion.mockImplementation(async (_id, error) =>
    publish({
      error,
      phase: error ? "error" : "completed",
      outcome: error ? "insertion-failed" : "inserted",
    }),
  );
  native.history.mockImplementation(async (_id, status, error = null) =>
    publish({ history: { status, error } }),
  );
  native.insert.mockResolvedValue(undefined);
  vi.spyOn(console, "warn").mockImplementation(() => {});
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("Phase 1 session finalization (native operations controlled)", () => {
  it("dismisses an asynchronous decoder error without replacing its outcome", async () => {
    const { result } = await mount();
    await act(() => result.current.toggle());
    await act(async () => {
      publish({
        phase: "error",
        error: { code: "transcription_failed", message: "decoder failed" },
      });
    });
    await act(() => vi.advanceTimersByTimeAsync(900));
    expect(native.hide).toHaveBeenCalled();
    expect(result.current.snapshot.phase).toBe("error");
    expect(native.cancel).not.toHaveBeenCalled();
  });
  it("restores an inserting snapshot without replaying its side effects", async () => {
    native.snapshot = {
      ...IDLE_SESSION,
      sessionId: "restored",
      revision: 8,
      phase: "inserting",
      finalText: "retained result",
    };
    const { result, history } = await mount();
    expect(result.current.snapshot.phase).toBe("inserting");
    expect(result.current.lastTranscript).toBe("retained result");
    expect(native.start).not.toHaveBeenCalled();
    expect(native.insert).not.toHaveBeenCalled();
    expect(history).not.toHaveBeenCalled();
  });
  it("preserves history and never retries insertion after a lost acknowledgement", async () => {
    native.insertion.mockRejectedValue(new Error("acknowledgement failed"));
    native.history.mockRejectedValue(new Error("state unavailable"));
    const { result, history } = await mount();
    await act(() => result.current.toggle());
    await act(() => result.current.toggle());
    expect(native.insert).toHaveBeenCalledTimes(1);
    expect(history).toHaveBeenCalledWith(
      "hello world",
      expect.any(String),
      expect.any(Object),
      "inserted",
    );
    expect(result.current.lastTranscript).toBe("hello world");
    expect(result.current.error).toContain("acknowledgement failed");
  });
  it("inserts the same formatted text that is retained and saved", async () => {
    const { result, history } = await mount({
      ...enabledSettings,
      outputFormatting: "sentence",
    });
    await act(() => result.current.toggle({ hud: false }));
    await act(() => result.current.toggle());
    expect(native.insert).toHaveBeenCalledWith(
      "Hello world.",
      DEFAULT_SETTINGS.insertMethod,
    );
    expect(history).toHaveBeenCalledWith(
      "Hello world.",
      expect.any(String),
      expect.any(Object),
      "inserted",
    );
    expect(result.current.lastTranscript).toBe("Hello world.");
    expect(result.current.snapshot.outcome).toBe("inserted");
    expect(result.current.snapshot.history.status).toBe("saved");
  });
  it("scratchpad and no speech never claim external insertion", async () => {
    const { result } = await mount();
    await act(() => result.current.toggle({ insert: false, hud: false }));
    await act(() => result.current.toggle());
    expect(native.insert).not.toHaveBeenCalled();
    expect(native.show).not.toHaveBeenCalled();
    expect(result.current.snapshot.outcome).toBe("scratchpad-ready");
    native.stop.mockImplementation(async () => {
      publish({ phase: "transcribing" });
      return "";
    });
    await act(() => result.current.toggle());
    await act(() => result.current.toggle());
    expect(result.current.snapshot.outcome).toBe("no-speech");
    expect(native.insert).not.toHaveBeenCalled();
  });
  it("retains and saves final text when insertion fails", async () => {
    native.insert.mockRejectedValue(new Error("simulated insertion failure"));
    const { result, history } = await mount();
    await act(() => result.current.toggle({ hud: false }));
    await act(() => result.current.toggle());
    expect(result.current.error).toContain("simulated insertion failure");
    expect(result.current.lastTranscript).toBe("hello world");
    expect(history).toHaveBeenCalled();
    expect(result.current.snapshot.outcome).toBe("insertion-failed");
    expect(result.current.snapshot.history.status).toBe("saved");
  });
  it("does not let an old dismissal hide a newer session", async () => {
    const { result } = await mount();
    await act(() => result.current.toggle());
    await act(() => result.current.toggle());
    await act(() => result.current.toggle());
    native.hide.mockClear();
    await act(() => vi.advanceTimersByTimeAsync(900));
    expect(result.current.active).toBe(true);
    expect(native.hide).not.toHaveBeenCalled();
  });
  it("remembers key release during pending startup", async () => {
    let ready!: () => void;
    native.start.mockImplementation((id, mode) => {
      publish({ ...IDLE_SESSION, sessionId: id, mode, phase: "starting" });
      return new Promise((resolve) => {
        ready = () => resolve(publish({ phase: "listening" }));
      });
    });
    await mount();
    await act(async () => {
      native.listeners.get("dictation-press")?.();
    });
    await act(async () => {
      native.listeners.get("dictation-release")?.();
    });
    await act(async () => {
      ready();
      await flush();
    });
    expect(native.stop).toHaveBeenCalledTimes(1);
  });
  it("keeps insertion success when history saving fails", async () => {
    const save = vi.fn(async (): Promise<"saved"> => {
      throw new Error("disk full");
    });
    const { result } = await mount(enabledSettings, save);
    await act(() => result.current.toggle());
    await act(() => result.current.toggle());
    expect(result.current.snapshot.outcome).toBe("inserted");
    expect(result.current.snapshot.history.status).toBe("failed");
    expect(result.current.lastTranscript).toBe("hello world");
  });
  it("does not save history when disabled", async () => {
    const { result, history } = await mount(
      DEFAULT_SETTINGS,
      vi.fn(async () => "not-requested" as const),
    );
    await act(() => result.current.toggle());
    await act(() => result.current.toggle());
    expect(history).toHaveBeenCalledOnce();
    expect(result.current.snapshot.history.status).toBe("not-requested");
  });
  it("waits for insertion before announcing success", async () => {
    let inserted!: () => void;
    native.insert.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          inserted = resolve;
        }),
    );
    const { result } = await mount();
    await act(() => result.current.toggle());
    let stopping!: Promise<void>;
    await act(async () => {
      stopping = result.current.toggle();
      await flush();
    });
    expect(result.current.snapshot.phase).toBe("inserting");
    expect(native.insertion).not.toHaveBeenCalled();
    await act(async () => {
      inserted();
      await stopping;
    });
    expect(result.current.snapshot.outcome).toBe("inserted");
  });
  it("cancels a pending startup without inserting its late result", async () => {
    let ready!: () => void;
    native.start.mockImplementation((id, mode) => {
      publish({ ...IDLE_SESSION, sessionId: id, mode, phase: "starting" });
      return new Promise((_resolve, reject) => {
        ready = () => reject(new Error("startup was cancelled"));
      });
    });
    const { result } = await mount();
    let starting!: Promise<void>;
    await act(async () => {
      starting = result.current.toggle();
      await flush();
    });
    await act(() => result.current.cancel());
    await act(async () => {
      ready();
      await starting;
    });
    expect(result.current.snapshot.phase).toBe("cancelled");
    expect(result.current.error).toBeNull();
    expect(native.insert).not.toHaveBeenCalled();
  });
});

it("does not start dictation before settings are loaded", async () => {
  const { result, rerender } = renderHook(
    ({ ready }) => useDictation(DEFAULT_SETTINGS, undefined, ready),
    { initialProps: { ready: false } },
  );
  await act(flush);
  expect(result.current.ready).toBe(false);
  await act(() => result.current.toggle());
  expect(native.start).not.toHaveBeenCalled();
  rerender({ ready: true });
  await act(flush);
  await act(() => result.current.toggle());
  expect(native.start).toHaveBeenCalledOnce();
});

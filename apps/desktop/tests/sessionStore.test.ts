import { describe, expect, it, vi } from "vitest";
import { createSessionStore } from "../src/lib/sessionStore";
import {
  IDLE_SESSION,
  type AudioLevel,
  type SessionSnapshot,
} from "../src/types/dictation";
import fixture from "./fixtures/session.json";

const tick = async () => {
  for (let i = 0; i < 8; i++) await Promise.resolve();
};
function setup() {
  let state!: (s: SessionSnapshot) => void;
  let audio!: (a: AudioLevel) => void;
  let resolve!: (s: SessionSnapshot) => void;
  const dispose = vi.fn();
  const query = vi.fn(
    () =>
      new Promise<SessionSnapshot>((r) => {
        resolve = r;
      }),
  );
  const store = createSessionStore({
    state: async (callback) => {
      state = callback;
      return dispose;
    },
    audio: async (callback) => {
      audio = callback;
      return dispose;
    },
    snapshot: query,
  });
  return {
    store,
    state: (s: SessionSnapshot) => state(s),
    audio: (a: AudioLevel) => audio(a),
    resolve: (s: SessionSnapshot) => resolve(s),
    dispose,
    query,
  };
}
const listening = (revision: number, sessionId = "a"): SessionSnapshot => ({
  ...IDLE_SESSION,
  sessionId,
  revision,
  phase: "listening",
});

describe("session subscriptions", () => {
  it("does not replace a received event with an older query response", async () => {
    const t = setup();
    const off = t.store.subscribe(() => {});
    await tick();
    t.state(listening(4));
    t.resolve(listening(2));
    await tick();
    expect(t.store.get().ready).toBe(true);
    expect(t.store.get().snapshot.revision).toBe(4);
    t.state(listening(3, "old"));
    expect(t.store.get().snapshot.sessionId).toBe("a");
    off();
  });
  it("separates audio notifications and ignores stale or duplicate samples", async () => {
    const t = setup();
    const changed = vi.fn();
    const levels = vi.fn();
    const off = t.store.subscribe(changed);
    const offAudio = t.store.subscribeLevel(levels);
    await tick();
    t.resolve(listening(1));
    await tick();
    changed.mockClear();
    t.audio({ sessionId: "a", sequence: 2, level: 0.6 });
    t.audio({ sessionId: "a", sequence: 1, level: 0.9 });
    t.audio({ sessionId: "old", sequence: 9, level: 1 });
    expect(t.store.getLevel()).toBe(0.6);
    expect(changed).not.toHaveBeenCalled();
    expect(levels).toHaveBeenCalledTimes(1);
    t.state({ ...listening(2), phase: "transcribing" });
    expect(t.store.getLevel()).toBe(0);
    t.audio({ sessionId: "a", sequence: 3, level: 1 });
    expect(t.store.getLevel()).toBe(0);
    t.state(listening(3, "b"));
    t.audio({ sessionId: "b", sequence: 1, level: 0.2 });
    expect(t.store.getLevel()).toBe(0.2);
    off();
    offAudio();
    expect(t.dispose).toHaveBeenCalledTimes(2);
  });
  it("disposes pending subscriptions on unmount and does not fetch", async () => {
    const t = setup();
    const off = t.store.subscribe(() => {});
    off();
    await tick();
    expect(t.dispose).toHaveBeenCalledTimes(2);
    expect(t.query).not.toHaveBeenCalled();
    expect(t.store.get().ready).toBe(false);
  });
  it("reports a failed snapshot query without enabling commands", async () => {
    const dispose = vi.fn();
    const store = createSessionStore({
      state: async () => dispose,
      audio: async () => dispose,
      snapshot: async () => {
        throw new Error("unavailable");
      },
    });
    const off = store.subscribe(() => {});
    await tick();
    expect(store.get().ready).toBe(false);
    expect(store.get().error).toContain("unavailable");
    expect(dispose).toHaveBeenCalledTimes(2);
    off();
  });
  it("uses the same serialized contract as Rust", () => {
    const failed: SessionSnapshot = {
      ...IDLE_SESSION,
      sessionId: "a",
      revision: 6,
      phase: "error",
      finalText: "hello",
      outcome: "insertion-failed",
      error: { code: "insertion_failed", message: "failed" },
      history: { status: "saved", error: null },
    };
    expect([IDLE_SESSION, failed]).toEqual(fixture);
  });
});

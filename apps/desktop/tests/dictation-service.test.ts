import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { listen, type Event } from "@tauri-apps/api/event";
import {
  dictationStart,
  dictationStop,
  dictationCopy,
  onDictationState,
  onDictationAudioLevel,
} from "../src/services/dictation";
import { IDLE_SESSION } from "../src/types/dictation";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

beforeEach(() => vi.resetAllMocks());

const subscriptions = [
  {
    subscribe: onDictationState,
    event: "dictation-state",
    payload: IDLE_SESSION,
  },
  {
    subscribe: onDictationAudioLevel,
    event: "dictation-audio-level",
    payload: { sessionId: "session-1", sequence: 2, level: 0.4 },
  },
];

describe("dictation event transport", () => {
  it.each(subscriptions)(
    "delivers $event and returns native cleanup",
    async ({ subscribe, event, payload }) => {
      const off = vi.fn();
      vi.mocked(listen).mockResolvedValue(off);
      const callback = vi.fn();
      const unsubscribe = await subscribe(callback);
      expect(listen).toHaveBeenCalledTimes(1);
      const [name, handler] = vi.mocked(listen).mock.calls[0];
      expect(name).toBe(event);
      handler({ event, id: 1, payload } as Event<unknown>);
      expect(callback).toHaveBeenCalledTimes(1);
      if (payload === undefined) expect(callback).toHaveBeenCalledWith();
      else expect(callback).toHaveBeenCalledWith(payload);
      expect(unsubscribe).toBe(off);
      unsubscribe();
      expect(off).toHaveBeenCalledTimes(1);
    },
  );

  it.each(subscriptions)(
    "propagates $event registration failures",
    async ({ subscribe }) => {
      const error = new Error("Native event registration unavailable");
      vi.mocked(listen).mockRejectedValue(error);
      const callback = vi.fn();
      await expect(subscribe(callback)).rejects.toBe(error);
      expect(callback).not.toHaveBeenCalled();
    },
  );
});

it("uses the backend-owned start/stop contract and explicit copy command", async () => {
  vi.mocked(invoke).mockResolvedValue(IDLE_SESSION);
  expect(await dictationStart("session-1", "dictation")).toBe(IDLE_SESSION);
  expect(invoke).toHaveBeenLastCalledWith("dictation_start", {
    sessionId: "session-1",
    mode: "dictation",
  });
  expect(await dictationStop("session-1")).toBe(IDLE_SESSION);
  expect(invoke).toHaveBeenLastCalledWith("dictation_stop", {
    sessionId: "session-1",
  });
  await dictationCopy("session-1", true);
  expect(invoke).toHaveBeenLastCalledWith("dictation_copy", {
    sessionId: "session-1",
    remaining: true,
  });
});

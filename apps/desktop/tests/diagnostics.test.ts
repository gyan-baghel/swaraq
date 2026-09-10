import { afterEach, describe, expect, it, vi } from "vitest";
import { createDiagnostics } from "../src/lib/diagnostics";

afterEach(() => vi.restoreAllMocks());

describe("opt-in diagnostics", () => {
  it("passes through results without logging or counting when disabled", async () => {
    const log = vi.spyOn(console, "debug").mockImplementation(() => {});
    const d = createDiagnostics(false);
    d.count("event.hud");
    expect(await d.measure("storage.history", async () => "private text")).toBe(
      "private text",
    );
    expect(d.snapshot()).toEqual({});
    expect(log).not.toHaveBeenCalled();
  });

  it("records bounded counters and timings without operation values", async () => {
    const log = vi.spyOn(console, "debug").mockImplementation(() => {});
    const d = createDiagnostics(true);
    d.count("event.hud");
    d.count("event.hud");
    expect(await d.measure("storage.history", async () => "private text")).toBe(
      "private text",
    );
    expect(d.snapshot()).toEqual({ "event.hud": 2, "storage.history": 1 });
    expect(JSON.stringify(log.mock.calls)).not.toContain("private text");
    const snapshot = d.snapshot();
    snapshot["event.hud"] = 100;
    expect(d.snapshot()["event.hud"]).toBe(2);
  });

  it("preserves rejection identity and logs no error content", async () => {
    const log = vi.spyOn(console, "debug").mockImplementation(() => {});
    const d = createDiagnostics(true);
    const error = new Error("private error details");
    await expect(
      d.measure("insertion", async () => {
        throw error;
      }),
    ).rejects.toBe(error);
    expect(log).toHaveBeenCalledWith(
      "swaraq-diagnostics",
      expect.objectContaining({ ok: false }),
    );
    expect(JSON.stringify(log.mock.calls)).not.toContain(
      "private error details",
    );
  });
});

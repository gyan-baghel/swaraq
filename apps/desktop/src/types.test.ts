import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS } from "./types";

describe("default application settings", () => {
  it("starts with a practical local transcription configuration", () => {
    expect(DEFAULT_SETTINGS).toMatchObject({
      model: "small",
      language: "auto",
      microphoneId: "default",
      confirmDiscard: true,
    });
  });
});

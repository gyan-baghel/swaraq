import { describe, expect, it } from "vitest";
import { formatTranscript } from "./legacy-format";
import { groupByDay } from "../src/pages/HistoryPage";
import { DEFAULT_SETTINGS, type HistoryEntry } from "../src/types";

describe("transcript formatting", () => {
  it("leaves verbatim text unchanged apart from boundary whitespace", () => {
    expect(formatTranscript("  hello   world  ", DEFAULT_SETTINGS)).toBe(
      "hello   world",
    );
  });
  it("performs deterministic sentence cleanup", () => {
    expect(
      formatTranscript("  hello   world  ", {
        ...DEFAULT_SETTINGS,
        outputFormatting: "sentence",
      }),
    ).toBe("Hello world.");
    expect(
      formatTranscript("already done!", {
        ...DEFAULT_SETTINGS,
        outputFormatting: "sentence",
      }),
    ).toBe("Already done!");
  });
  it("applies case-insensitive whole-phrase vocabulary replacements", () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      customVocabulary: [{ id: "1", source: "swar aq", replacement: "Swaraq" }],
    };
    expect(formatTranscript("use SWAR AQ now", settings)).toBe(
      "use Swaraq now",
    );
    expect(formatTranscript("xswar aq", settings)).toBe("xswar aq");
  });
});

describe("history grouping", () => {
  const at = (id: string, createdAt: string): HistoryEntry => ({
    id,
    text: id,
    createdAt,
    modelId: "nemotron-en-int8",
    language: "auto",
  });

  // Built from local components, not UTC strings: grouping is by local
  // calendar day, so a fixed-offset literal would land in a different bucket
  // depending on the machine's timezone.
  const localIso = (day: number, hour: number) =>
    new Date(2026, 7, day, hour).toISOString();

  it("buckets consecutive entries by calendar day, newest group first", () => {
    const now = new Date(2026, 7, 17, 12).getTime();
    const groups = groupByDay(
      [
        at("a", localIso(17, 11)),
        at("b", localIso(17, 9)),
        at("c", localIso(16, 18)),
        at("d", localIso(2, 10)),
      ],
      now,
    );

    expect(
      groups.map((group) => group.entries.map((entry) => entry.id)),
    ).toEqual([["a", "b"], ["c"], ["d"]]);
    expect(groups[0].label).toBe("Today");
    expect(groups[1].label).toBe("Yesterday");
    expect(groups[2].label).not.toMatch(/Today|Yesterday/);
  });

  it("keeps unparseable timestamps in the list rather than dropping them", () => {
    const groups = groupByDay(
      [at("x", "not a date")],
      new Date(2026, 7, 17, 12).getTime(),
    );
    expect(groups).toHaveLength(1);
    expect(groups[0].label).toBe("Earlier");
  });
});

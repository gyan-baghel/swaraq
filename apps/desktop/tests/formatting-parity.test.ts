import { expect, it } from "vitest";
import cases from "./fixtures/formatting.json";
import { formatTranscript } from "./legacy-format";
import { DEFAULT_SETTINGS, type AppSettings } from "../src/types";
it.each(cases)(
  "matches the frozen frontend formatter: $input",
  ({ input, settings, expected }) => {
    expect(
      formatTranscript(input, {
        ...DEFAULT_SETTINGS,
        ...settings,
      } as AppSettings),
    ).toBe(expected);
  },
);

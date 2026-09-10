// Frozen Phase 4 reference for cross-language parity; never used by application code.
import type { AppSettings } from "../src/types";
export function formatTranscript(text: string, settings: AppSettings): string {
  let formatted = text.trim();
  if (settings.outputFormatting === "sentence" && formatted) {
    formatted = formatted.replace(/\s+/g, " ");
    formatted = formatted.replace(
      /^([^\p{L}]*)(\p{L})/u,
      (_, prefix: string, letter: string) =>
        prefix + letter.toLocaleUpperCase(),
    );
    if (!/[.!?…]$/.test(formatted)) formatted += ".";
  }
  for (const entry of settings.customVocabulary) {
    const phrase = entry.source.trim();
    if (!phrase) continue;
    const escaped = Array.from(phrase)
      .map((char) => ("\\^$.*+?()[]{}|".includes(char) ? "\\" + char : char))
      .join("");
    const pattern = new RegExp(
      "(^|[^\\p{L}\\p{N}])(" + escaped + ")(?=$|[^\\p{L}\\p{N}])",
      "giu",
    );
    formatted = formatted.replace(
      pattern,
      (_match, prefix: string) => prefix + entry.replacement,
    );
  }
  return formatted;
}

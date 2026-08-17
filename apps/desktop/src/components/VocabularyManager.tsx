import { ArrowRight, Plus, Trash2 } from "lucide-react";
import type { VocabularyEntry } from "../types";
import { useAppDialog } from "./AppDialog";
import { SettingsButton, SettingsGroup } from "./SettingsControls";

export default function VocabularyManager({
  entries,
  onChange,
}: {
  entries: VocabularyEntry[];
  onChange: (entries: VocabularyEntry[]) => void;
}) {
  const dialog = useAppDialog();
  const add = async () => {
    const source = await dialog.prompt({
      title: "Add custom vocabulary",
      inputLabel: "Spoken phrase",
      placeholder: "What Swaraq may recognize",
      confirmLabel: "Continue",
      confirmIcon: ArrowRight,
    });
    if (!source?.trim()) return;
    if (
      entries.some(
        (entry) =>
          entry.source.trim().toLocaleLowerCase() ===
          source.trim().toLocaleLowerCase(),
      )
    ) {
      await dialog.alert({
        title: "Phrase already exists",
        message:
          "Choose a different spoken phrase or remove the existing entry first.",
      });
      return;
    }
    const replacement = await dialog.prompt({
      title: "Choose the replacement",
      message: `When Swaraq hears “${source.trim()}”, replace it with:`,
      inputLabel: "Replacement",
      initialValue: source.trim(),
      confirmLabel: "Add phrase",
      confirmIcon: Plus,
    });
    if (replacement === null) return;
    onChange([
      ...entries,
      { id: crypto.randomUUID(), source: source.trim(), replacement },
    ]);
  };
  return (
    <SettingsGroup label="Custom vocabulary">
      <div className="flex flex-wrap items-center gap-3 px-4 py-3">
        <p className="min-w-0 flex-1 max-w-prose text-xs leading-5 text-muted">
          Names and jargon the model tends to mishear. Matches are replaced
          locally after transcription, so nothing extra is sent anywhere.
        </p>
        <SettingsButton
          icon={Plus}
          label="Add phrase"
          onClick={() => void add()}
        />
      </div>
      {entries.map((entry) => (
        <div
          key={entry.id}
          className="flex items-center gap-3 px-4 py-2.5 text-sm"
        >
          <span className="min-w-0 flex-1 truncate text-ink">
            <span className="font-medium">{entry.source}</span>
            <span aria-hidden="true" className="mx-2 text-subtle">
              →
            </span>
            <span className="text-muted">{entry.replacement}</span>
          </span>
          <button
            type="button"
            aria-label={`Remove ${entry.source}`}
            onClick={() =>
              onChange(entries.filter((item) => item.id !== entry.id))
            }
            className="grid size-7 shrink-0 place-items-center rounded-md text-subtle transition-colors hover:bg-danger-soft hover:text-danger"
          >
            <Trash2 aria-hidden="true" className="size-4" />
          </button>
        </div>
      ))}
    </SettingsGroup>
  );
}

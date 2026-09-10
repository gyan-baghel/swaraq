import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  Check,
  ClipboardPaste,
  Clock,
  Copy,
  History,
  Trash2,
} from "lucide-react";
import { useApp } from "../../app/AppProvider";
import { useAppDialog } from "../../components/AppDialog";
import {
  Control,
  SettingsButton,
  SettingsGroup,
  SettingsNote,
  SettingsSection,
  Toggle,
  useConfirmed,
} from "../../components/SettingsControls";
import { Select, SelectItem } from "../../components/ui/select";

export default function PrivacyPage() {
  const { history, settings, update } = useApp();
  const dialog = useAppDialog();
  const [copied, markCopied] = useConfirmed();
  const [imported, markImported] = useConfirmed();
  const importSettings = async () => {
    try {
      const parsed = JSON.parse(await readText()) as { settings?: unknown };
      if (
        !parsed.settings ||
        typeof parsed.settings !== "object" ||
        Array.isArray(parsed.settings)
      )
        throw new Error("Settings must be an object");
      if (!(await update(parsed.settings)))
        throw new Error(
          "Settings could not be saved or applied; check the storage status and retry",
        );
      markImported();
    } catch (cause) {
      await dialog.alert({
        title: "Could not import settings",
        message: cause instanceof Error ? cause.message : String(cause),
      });
    }
  };
  return (
    <SettingsSection
      title="Privacy & data"
      description="Speech is transcribed on this device and the audio is never written to disk. Only the text below is kept, and only if you ask for it."
    >
      <SettingsGroup label="Transcript history">
        <Control
          icon={History}
          label="Keep a local history"
          description="Stores finished transcripts on this device so you can copy them again from the home screen."
        >
          <Toggle
            checked={settings.historyEnabled}
            onChange={(historyEnabled) => update({ historyEnabled })}
            label="Local transcript history"
          />
        </Control>
        {settings.historyEnabled && (
          <Control
            icon={Clock}
            label="Keep entries for"
            description="Older transcripts are removed automatically."
          >
            <Select
              label="History retention"
              value={
                settings.historyRetentionDays === null
                  ? "forever"
                  : String(settings.historyRetentionDays)
              }
              onValueChange={(value) =>
                update({
                  historyRetentionDays:
                    value === "forever" ? null : (Number(value) as 7 | 30 | 90),
                })
              }
            >
              <SelectItem value="7">7 days</SelectItem>
              <SelectItem value="30">30 days</SelectItem>
              <SelectItem value="90">90 days</SelectItem>
              <SelectItem value="forever">Forever</SelectItem>
            </Select>
          </Control>
        )}
        {history.entries.length > 0 && (
          <div className="flex flex-wrap items-center gap-3 px-4 py-3">
            <p className="min-w-0 flex-1 text-xs leading-5 text-muted">
              {history.entries.length} transcript
              {history.entries.length === 1 ? "" : "s"} stored on this device.
            </p>
            <SettingsButton
              icon={Trash2}
              label="Clear history"
              tone="danger"
              onClick={() =>
                void dialog
                  .confirm({
                    title: "Clear transcript history?",
                    message: `Permanently remove ${history.entries.length} locally stored history entries.`,
                    confirmLabel: "Clear history",
                    confirmIcon: Trash2,
                    tone: "danger",
                  })
                  .then((confirmed) => confirmed && history.clear())
              }
            />
          </div>
        )}
      </SettingsGroup>

      <SettingsGroup label="Your settings">
        <div className="flex flex-wrap items-center gap-3 px-4 py-3">
          <p className="min-w-0 flex-1 text-xs leading-5 text-muted">
            Move your preferences to another machine through the clipboard.
            Transcripts and models are never included.
          </p>
          <div className="flex flex-wrap gap-2">
            <SettingsButton
              icon={copied ? Check : Copy}
              label={copied ? "Copied" : "Copy"}
              onClick={() =>
                void writeText(
                  JSON.stringify({ version: 1, settings }, null, 2),
                ).then(markCopied)
              }
            />
            <SettingsButton
              icon={imported ? Check : ClipboardPaste}
              label={imported ? "Imported" : "Import"}
              onClick={() => void importSettings()}
            />
          </div>
        </div>
      </SettingsGroup>

      <SettingsNote>
        Nothing here is uploaded. Swaraq has no account, and reaches the network
        only when you download a model.
      </SettingsNote>
    </SettingsSection>
  );
}

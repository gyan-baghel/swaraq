import { Languages, Sparkles, Trash2, Wand2 } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useApp } from "../../app/AppProvider";
import { useAppDialog } from "../../components/AppDialog";
import ModelPrompt from "../../components/ModelPrompt";
import {
  Control,
  SettingsButton,
  SettingsGroup,
  SettingsSection,
} from "../../components/SettingsControls";
import { Select, SelectItem } from "../../components/ui/select";
import VocabularyManager from "../../components/VocabularyManager";
import {
  deleteModel,
  formatBytes,
  modelLanguages,
} from "../../services/transcription";
import type { AppSettings } from "../../types";

export default function TranscriptionPage() {
  const { models, refreshModels, settings, update } = useApp();
  const dialog = useAppDialog();
  const [languages, setLanguages] = useState<string[]>([]);
  const selected = useMemo(
    () => models.find((model) => model.id === settings.model),
    [models, settings.model],
  );
  const others = models.filter(
    (model) => model.installed && model.id !== settings.model,
  );
  useEffect(() => {
    let active = true;
    modelLanguages(settings.model)
      .then((list) => active && setLanguages(list))
      .catch(() => active && setLanguages([]));
    return () => {
      active = false;
    };
  }, [settings.model]);
  const chooseModel = (model: string) => {
    update({ model });
  };
  return (
    <SettingsSection
      title="Transcription"
      description="Speech models run on this device. Model changes apply to your next dictation; an active dictation keeps its selected model."
    >
      <SettingsGroup label="Model">
        <Control
          icon={Sparkles}
          label="Speech model"
          description={selected?.detail}
        >
          <Select
            label="Speech model"
            value={settings.model}
            onValueChange={chooseModel}
          >
            {models.map((model) => (
              <SelectItem key={model.id} value={model.id}>
                {model.label}
                {model.installed
                  ? " · Installed"
                  : ` · ${formatBytes(model.bytes)}`}
              </SelectItem>
            ))}
          </Select>
        </Control>
        {selected && !selected.installed && (
          <div className="flex flex-wrap items-center gap-3 px-4 py-3">
            <p className="min-w-0 flex-1 text-xs leading-5 text-muted">
              {selected.label} is not on this device yet. Dictation will not
              start until it is downloaded.
            </p>
            <ModelPrompt model={selected} onDownloaded={refreshModels} />
          </div>
        )}
      </SettingsGroup>

      {others.length > 0 && (
        <SettingsGroup label="Also downloaded">
          {others.map((model) => (
            <div
              key={model.id}
              className="flex items-center gap-3 px-4 py-2.5 text-sm"
            >
              <span className="min-w-0 flex-1 truncate text-ink">
                {model.label}
                <span className="ml-2 text-subtle">
                  {formatBytes(model.bytes)}
                </span>
              </span>
              <SettingsButton
                icon={Trash2}
                label="Delete"
                tone="danger"
                onClick={() =>
                  void dialog
                    .confirm({
                      title: `Delete ${model.label}?`,
                      message: `This will remove ${formatBytes(model.bytes)} of model files from this device. You can download it again later.`,
                      confirmLabel: "Delete model",
                      confirmIcon: Trash2,
                      tone: "danger",
                    })
                    .then(async (confirmed) => {
                      if (!confirmed) return;
                      try {
                        await deleteModel(model.id);
                        await refreshModels();
                      } catch (cause) {
                        await dialog.alert({
                          title: "Could not delete model",
                          message:
                            cause instanceof Error
                              ? cause.message
                              : String(cause),
                        });
                      }
                    })
                }
              />
            </div>
          ))}
        </SettingsGroup>
      )}

      <SettingsGroup label="Output">
        {languages.length > 0 && (
          <Control
            icon={Languages}
            label="Language"
            description={
              languages.includes("auto")
                ? "Auto-detect works well for one language at a time. Pick a locale if you switch mid-sentence."
                : "This model recognizes one language at a time. Change it here before you dictate in another."
            }
          >
            <Select
              label="Language"
              // The setting is shared by every model, so it can name a
              // language this one lacks; the backend then uses the first.
              value={
                languages.includes(settings.language)
                  ? settings.language
                  : languages[0]
              }
              onValueChange={(language) => update({ language })}
            >
              {languages.map((code) => (
                <SelectItem key={code} value={code}>
                  {code === "auto" ? "Auto-detect" : code}
                </SelectItem>
              ))}
            </Select>
          </Control>
        )}
        <Control
          icon={Wand2}
          label="Formatting"
          description="Sentence cleanup capitalises the first word and adds a full stop. Verbatim inserts exactly what was heard."
        >
          <Select
            label="Formatting"
            value={settings.outputFormatting}
            onValueChange={(value) =>
              update({
                outputFormatting: value as AppSettings["outputFormatting"],
              })
            }
          >
            <SelectItem value="verbatim">Verbatim</SelectItem>
            <SelectItem value="sentence">Sentence cleanup</SelectItem>
          </Select>
        </Control>
      </SettingsGroup>

      <VocabularyManager
        entries={settings.customVocabulary}
        onChange={(customVocabulary) => update({ customVocabulary })}
      />
    </SettingsSection>
  );
}

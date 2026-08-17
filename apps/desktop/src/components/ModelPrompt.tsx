import { openUrl } from "@tauri-apps/plugin-opener";
import { Download } from "lucide-react";
import { useState } from "react";
import { MODEL_LICENSE } from "../lib/licenses";
import { downloadModel, formatBytes } from "../services/transcription";
import type { ModelInfo } from "../types";
import { SettingsButton } from "./SettingsControls";

export default function ModelPrompt({
  model,
  onDownloaded,
}: {
  model: ModelInfo;
  onDownloaded: () => void;
}) {
  const [progress, setProgress] = useState<number | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const run = async () => {
    setFailed(null);
    setProgress(0);
    try {
      await downloadModel(model.id, (update) => {
        if (update.event === "progress" && update.total > 0)
          setProgress(update.received / update.total);
        else if (update.event === "failed") setFailed(update.message);
      });
      onDownloaded();
    } catch (cause) {
      setFailed(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setProgress(null);
    }
  };

  if (progress !== null) {
    const percent = Math.round(progress * 100);
    return (
      <div className="w-full min-w-48 sm:max-w-xs">
        <div className="mb-1.5 flex justify-between gap-2 text-xs text-muted">
          <span className="truncate">Downloading {model.label}</span>
          <span className="tabular-nums">{percent}%</span>
        </div>
        <div
          role="progressbar"
          aria-label={`Downloading ${model.label}`}
          aria-valuenow={percent}
          aria-valuemin={0}
          aria-valuemax={100}
          className="h-1.5 overflow-hidden rounded-full bg-line"
        >
          <div
            className="h-full rounded-full bg-primary transition-[width] duration-300"
            style={{ width: `${percent}%` }}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="min-w-0">
      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-2">
        <SettingsButton
          icon={Download}
          tone="primary"
          label={`Download · ${formatBytes(model.bytes)}`}
          onClick={() => void run()}
        />
        {failed && (
          <p role="alert" className="text-xs text-danger">
            {failed}
          </p>
        )}
      </div>
      {/* The weights are not covered by this app's licence, and downloading
          them is the moment the user accepts NVIDIA's. Say so beforehand. */}
      <p className="mt-2 max-w-prose text-xs leading-5 text-subtle">
        Model weights are provided by NVIDIA under the{" "}
        <button
          type="button"
          onClick={() => void openUrl(MODEL_LICENSE.url).catch(() => undefined)}
          className="rounded-sm font-medium text-muted underline underline-offset-2 hover:text-ink"
        >
          {MODEL_LICENSE.name}
        </button>
        , not Swaraq&rsquo;s own licence.
      </p>
    </div>
  );
}

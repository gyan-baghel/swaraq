import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, Copy, Cpu, ExternalLink, Info, Keyboard } from "lucide-react";
import { useEffect, useState } from "react";
import { useApp } from "../../app/AppProvider";
import {
  Control,
  SettingsButton,
  SettingsGroup,
  SettingsNote,
  SettingsSection,
  useConfirmed,
} from "../../components/SettingsControls";
import { NOTICES } from "../../lib/licenses";
import {
  insertionCapabilities,
  type Capabilities,
} from "../../services/insertion";

export default function AboutPage() {
  const { settings, model } = useApp();
  const [capabilities, setCapabilities] = useState<Capabilities | null>(null);
  const [copied, markCopied] = useConfirmed();
  useEffect(() => {
    void insertionCapabilities()
      .then(setCapabilities)
      .catch(() => setCapabilities(null));
  }, []);
  const diagnostics = {
    version: "0.1.0",
    platform: navigator.platform,
    model: settings.model,
    microphone: settings.microphoneId,
    insertion: capabilities,
  };
  return (
    <SettingsSection
      title="About"
      description="Version and runtime details for this installation."
    >
      <SettingsGroup>
        <Control icon={Info} label="Version">
          <span className="text-sm text-muted tabular-nums">0.1.0</span>
        </Control>
        <Control
          icon={Keyboard}
          label="Insertion backend"
          description="How text reaches other applications on this system."
        >
          <span className="text-sm text-muted">
            {capabilities?.backend ?? "Detecting…"}
          </span>
        </Control>
        <Control icon={Cpu} label="Active model">
          <span className="text-sm text-muted">
            {model?.label ?? settings.model}
          </span>
        </Control>
        <div className="flex flex-wrap items-center gap-3 px-4 py-3">
          <p className="min-w-0 flex-1 text-xs leading-5 text-muted">
            Copies the details above as JSON, for bug reports.
          </p>
          <SettingsButton
            icon={copied ? Check : Copy}
            label={copied ? "Copied" : "Copy diagnostics"}
            onClick={() =>
              void writeText(JSON.stringify(diagnostics, null, 2)).then(
                markCopied,
              )
            }
          />
        </div>
      </SettingsGroup>

      <SettingsGroup label="Open source notices">
        {NOTICES.map((notice) => (
          <div
            key={notice.name}
            className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-4 py-2.5"
          >
            <button
              type="button"
              onClick={() => void openUrl(notice.url).catch(() => undefined)}
              className="group inline-flex items-center gap-1.5 rounded-sm text-sm font-medium text-ink"
            >
              <span className="group-hover:underline group-hover:underline-offset-2">
                {notice.name}
              </span>
              <ExternalLink
                aria-hidden="true"
                className="size-3 shrink-0 text-subtle"
              />
            </button>
            <span className="min-w-0 flex-1 text-xs text-subtle">
              {notice.role}
            </span>
            <span className="text-xs text-muted">{notice.license}</span>
          </div>
        ))}
      </SettingsGroup>

      <SettingsNote>
        Speech model weights are licensed separately by their providers, not
        under Swaraq&rsquo;s own terms. Update checking will be enabled once a
        signed release endpoint is configured.
      </SettingsNote>
    </SettingsSection>
  );
}

import { Mic, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { useApp } from "../../app/AppProvider";
import MicrophoneTest from "../../components/MicrophoneTest";
import {
  Control,
  SettingsButton,
  SettingsGroup,
  SettingsSection,
} from "../../components/SettingsControls";
import { Select, SelectItem } from "../../components/ui/select";
import { audioDevices } from "../../services/insertion";

export default function AudioPage() {
  const { settings, update } = useApp();
  const [devices, setDevices] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const refresh = async () => {
    setRefreshing(true);
    setProblem(null);
    try {
      setDevices(await audioDevices());
    } catch (cause) {
      setProblem(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setRefreshing(false);
    }
  };
  useEffect(() => {
    void refresh();
  }, []);
  return (
    <SettingsSection
      title="Audio"
      description="Choose the microphone Swaraq listens to, and check that it is picking you up."
    >
      <SettingsGroup label="Input">
        <Control
          icon={Mic}
          label="Microphone"
          description="Swaraq only opens this device while you are holding the key."
        >
          <div className="flex items-center gap-2">
            <Select
              label="Microphone"
              value={settings.microphoneId}
              onValueChange={(microphoneId) => update({ microphoneId })}
            >
              <SelectItem value="default">System default</SelectItem>
              {devices.map((name) => (
                <SelectItem key={name} value={name}>
                  {name}
                </SelectItem>
              ))}
            </Select>
            <SettingsButton
              icon={RefreshCw}
              label={refreshing ? "Refreshing…" : "Refresh"}
              disabled={refreshing}
              onClick={() => void refresh()}
            />
          </div>
        </Control>
        <MicrophoneTest device={settings.microphoneId} />
      </SettingsGroup>
      {problem && (
        <p role="alert" className="px-1 text-sm text-danger">
          Could not load microphones: {problem}
        </p>
      )}
    </SettingsSection>
  );
}

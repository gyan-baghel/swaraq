import { Power } from "lucide-react";
import { useEffect, useState } from "react";
import { autostartEnabled, setAutostart } from "../services/insertion";
import { Control, Toggle } from "./SettingsControls";

export default function AutostartToggle() {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    autostartEnabled()
      .then((value) => live && setEnabled(value))
      .catch(() => live && setEnabled(false));
    return () => {
      live = false;
    };
  }, []);
  if (enabled === null) return null;
  const change = async (next: boolean) => {
    setProblem(null);
    try {
      setEnabled(await setAutostart(next));
    } catch (cause) {
      setProblem(cause instanceof Error ? cause.message : String(cause));
    }
  };
  return (
    <div>
      <Control
        icon={Power}
        label="Start at login"
        description="Swaraq launches to the tray so the hold key works right away."
      >
        <Toggle
          checked={enabled}
          onChange={(value) => void change(value)}
          label="Start at login"
        />
      </Control>
      {problem && (
        <p role="alert" className="px-4 pb-3 text-xs text-danger">
          {problem}
        </p>
      )}
    </div>
  );
}

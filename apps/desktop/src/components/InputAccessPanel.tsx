import { Check, Code2, Shield, ShieldCheck } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import {
  grantInputAccess,
  inputAccessScript,
  inputAccessStatus,
  type InputAccessStatus,
} from "../services/insertion";
import { SettingsButton } from "./SettingsControls";

export default function InputAccessPanel() {
  const [status, setStatus] = useState<InputAccessStatus | null>(null);
  const [script, setScript] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const refresh = useCallback(
    async () => setStatus(await inputAccessStatus().catch(() => null)),
    [],
  );
  useEffect(() => {
    void refresh();
  }, [refresh]);
  if (!status) return null;
  const grant = async () => {
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await grantInputAccess());
    } catch (cause) {
      setProblem(cause instanceof Error ? cause.message : String(cause));
      await refresh();
    } finally {
      setBusy(false);
    }
  };
  const toggleScript = async () => {
    if (script) {
      setScript(null);
      return;
    }
    setScript(await inputAccessScript().catch(() => null));
  };
  return (
    <div
      className={[
        "rounded-[10px] border p-4",
        status.ready
          ? "border-line bg-surface"
          : "border-warning/30 bg-warning-soft",
      ].join(" ")}
    >
      <div className="flex items-start gap-3">
        <span
          aria-hidden="true"
          className={status.ready ? "text-success" : "text-warning"}
        >
          {status.ready ? (
            <Check className="size-4" />
          ) : (
            <Shield className="size-4" />
          )}
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium text-ink">Input access</p>
          <p className="mt-1 max-w-prose text-xs leading-5 text-muted">
            {status.detail}
          </p>
        </div>
      </div>
      {!status.ready && (
        <div className="mt-3 flex flex-wrap items-center gap-2 pl-7">
          <SettingsButton
            icon={ShieldCheck}
            label={busy ? "Waiting for authorisation…" : "Grant input access"}
            tone="primary"
            disabled={busy}
            onClick={() => void grant()}
          />
          <SettingsButton
            icon={Code2}
            label={script ? "Hide script" : "What will this run?"}
            tone="ghost"
            onClick={() => void toggleScript()}
          />
        </div>
      )}
      {script && (
        <pre className="mt-3 max-h-48 overflow-auto rounded-lg border border-line bg-raised p-3 font-mono text-xs leading-5 whitespace-pre-wrap text-ink">
          {script}
        </pre>
      )}
      {problem && (
        <p role="alert" className="mt-2 pl-7 text-xs text-danger">
          {problem}
        </p>
      )}
    </div>
  );
}

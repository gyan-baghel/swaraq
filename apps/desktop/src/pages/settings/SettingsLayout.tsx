import { useDiagnosticRender } from "../../lib/diagnostics";
import {
  ArrowLeft,
  AudioLines,
  Info,
  Keyboard,
  Mic,
  RotateCcw,
  ShieldCheck,
  SlidersHorizontal,
} from "lucide-react";
import { NavLink, Outlet, useNavigate } from "react-router-dom";
import { useApp } from "../../app/AppProvider";
import { useAppDialog } from "../../components/AppDialog";

const sections = [
  ["general", "General", SlidersHorizontal],
  ["audio", "Audio", Mic],
  ["transcription", "Transcription", AudioLines],
  ["dictation", "Dictation", Keyboard],
  ["privacy", "Privacy & data", ShieldCheck],
  ["about", "About", Info],
] as const;

export default function SettingsLayout() {
  useDiagnosticRender("render.settings");
  const { reset } = useApp();
  const dialog = useAppDialog();
  const navigate = useNavigate();
  return (
    <main className="flex h-full min-h-0 flex-col overflow-hidden">
      <div className="grid min-h-0 flex-1 md:grid-cols-[13rem_1fr]">
        <aside className="flex min-h-0 flex-col border-b border-line bg-surface md:border-r md:border-b-0">
          <div className="flex shrink-0 items-center gap-2 px-3 py-3">
            <button
              type="button"
              onClick={() => navigate("/")}
              className="grid size-8 shrink-0 place-items-center rounded-md text-subtle transition-colors hover:bg-raised hover:text-ink"
            >
              <ArrowLeft aria-hidden="true" className="size-4" />
              <span className="sr-only">Back</span>
            </button>
            <h1 className="text-sm font-semibold tracking-[-0.01em] text-ink">
              Settings
            </h1>
          </div>

          <nav
            aria-label="Settings sections"
            className="flex gap-1 overflow-x-auto px-2 pb-2 md:min-h-0 md:flex-1 md:flex-col md:overflow-x-hidden md:overflow-y-auto"
          >
            {sections.map(([path, label, Icon]) => (
              <NavLink
                key={path}
                to={path}
                className={({ isActive }) =>
                  [
                    "flex shrink-0 items-center gap-2.5 rounded-md px-2.5 py-2 text-sm transition-colors",
                    isActive
                      ? "bg-primary-soft font-semibold text-ink"
                      : "font-medium text-muted hover:bg-raised hover:text-ink",
                  ].join(" ")
                }
              >
                <Icon aria-hidden="true" className="size-4 stroke-[1.75]" />
                {label}
              </NavLink>
            ))}
          </nav>

          <div className="shrink-0 border-t border-line p-2">
            <button
              type="button"
              onClick={() =>
                void dialog
                  .confirm({
                    title: "Reset settings?",
                    message:
                      "All preferences will return to their defaults. Downloaded models will not be removed.",
                    confirmLabel: "Reset settings",
                    confirmIcon: RotateCcw,
                    tone: "danger",
                  })
                  .then((confirmed) => confirmed && reset())
              }
              className="flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-sm font-medium text-muted transition-colors hover:bg-raised hover:text-ink"
            >
              <RotateCcw aria-hidden="true" className="size-4" />
              Reset to defaults
            </button>
          </div>
        </aside>
        <div className="min-h-0 overflow-y-auto px-5 py-6 md:px-8 md:py-8">
          <Outlet />
        </div>
      </div>
    </main>
  );
}

import { getCurrentWindow } from "@tauri-apps/api/window";
import { History, Minus, Settings, Square, X } from "lucide-react";
import Logo from "./Logo";

const control =
  "grid size-7 place-items-center rounded-md text-subtle transition-colors hover:bg-raised hover:text-ink";

export default function TitleBar({
  onGoHome,
  onOpenHistory,
  onOpenSettings,
  historyActive = false,
  settingsActive = false,
}: {
  onGoHome: () => void;
  onOpenHistory: () => void;
  onOpenSettings: () => void;
  historyActive?: boolean;
  settingsActive?: boolean;
}) {
  const appWindow = getCurrentWindow();

  return (
    <header
      data-tauri-drag-region
      className="flex h-11 shrink-0 items-center gap-2 border-b border-line bg-surface px-3"
    >
      <div data-tauri-drag-region className="flex flex-1 items-center">
        <button
          type="button"
          aria-label="Swaraq home"
          onClick={onGoHome}
          className="-mx-1.5 flex items-center gap-2 rounded-md px-1.5 py-1 transition-colors hover:bg-raised"
        >
          <Logo className="h-3.5 w-auto shrink-0 text-ink" />
          <span className="text-sm font-semibold tracking-[-0.01em] text-ink">
            Swaraq
          </span>
        </button>
      </div>

      <div className="flex items-center gap-0.5">
        <button
          type="button"
          aria-label="Open history"
          aria-current={historyActive ? "page" : undefined}
          disabled={historyActive}
          onClick={onOpenHistory}
          className={`${control} disabled:bg-primary-soft disabled:text-ink`}
        >
          <History className="size-4" strokeWidth={1.75} />
        </button>
        <button
          type="button"
          aria-label="Open settings"
          aria-current={settingsActive ? "page" : undefined}
          disabled={settingsActive}
          onClick={onOpenSettings}
          className={`${control} mr-1 disabled:bg-primary-soft disabled:text-ink`}
        >
          <Settings className="size-4" strokeWidth={1.75} />
        </button>
        <button
          type="button"
          aria-label="Minimize window"
          onClick={() => void appWindow.minimize()}
          className={control}
        >
          <Minus className="size-4" />
        </button>
        <button
          type="button"
          aria-label="Maximize window"
          onClick={() => void appWindow.toggleMaximize()}
          className={control}
        >
          <Square className="size-3.5" strokeWidth={1.75} />
        </button>
        <button
          type="button"
          aria-label="Close window"
          onClick={() => void appWindow.close()}
          className={`${control} hover:bg-danger hover:text-white`}
        >
          <X className="size-4" />
        </button>
      </div>
    </header>
  );
}

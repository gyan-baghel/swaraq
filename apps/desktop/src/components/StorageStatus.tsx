import { useApp } from "../app/AppProvider";

export default function StorageStatus() {
  const { storage, history } = useApp();
  return (
    <>
      {[
        { label: "Settings", state: storage },
        { label: "History", state: history },
      ].map(({ label, state }) => {
        const { snapshot, error } = state;
        if (snapshot.ready && !error && !snapshot.warnings.length) return null;
        return (
          <div
            key={label}
            role={error ? "alert" : "status"}
            className="flex items-center gap-3 border-b border-line bg-surface px-4 py-2 text-sm text-ink"
          >
            <div className="min-w-0 flex-1">
              <strong>{label}: </strong>
              {error ??
                (!snapshot.ready ? "Loading…" : snapshot.warnings.join(". "))}
              {snapshot.persistence === "unsaved" && (
                <p>
                  Changes are available for this session but have not been fully
                  saved.
                </p>
              )}
              {snapshot.applicationError && (
                <p>
                  Requested shortcut: {storage.settings.holdKey}. Applied
                  shortcut: {snapshot.appliedHoldKey ?? "unavailable"}.
                </p>
              )}
            </div>
            {error && (
              <button
                type="button"
                className="rounded border border-line px-3 py-1"
                onClick={() => void state.retry()}
              >
                Retry
              </button>
            )}
          </div>
        );
      })}
    </>
  );
}

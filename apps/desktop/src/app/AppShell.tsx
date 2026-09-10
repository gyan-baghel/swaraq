import { Outlet, useLocation, useNavigate } from "react-router-dom";
import { AppDialogProvider } from "../components/AppDialog";
import StorageStatus from "../components/StorageStatus";
import TitleBar from "../components/TitleBar";
import { useApp } from "./AppProvider";

export default function AppShell() {
  const { dark } = useApp();
  const location = useLocation();
  const navigate = useNavigate();
  const settingsActive = location.pathname.startsWith("/settings");
  const historyActive = location.pathname.startsWith("/history");

  return (
    <div
      className={`${dark ? "dark" : ""} flex h-screen min-w-80 flex-col overflow-hidden bg-canvas font-sans text-ink antialiased`}
    >
      <AppDialogProvider>
        <TitleBar
          onGoHome={() => navigate("/")}
          historyActive={historyActive}
          settingsActive={settingsActive}
          onOpenHistory={() => navigate("/history")}
          onOpenSettings={() => navigate("/settings/general")}
        />
        <StorageStatus />
        <div className="min-h-0 flex-1 overflow-hidden">
          <Outlet />
        </div>
      </AppDialogProvider>
    </div>
  );
}

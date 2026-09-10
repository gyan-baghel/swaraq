import { getCurrentWindow } from "@tauri-apps/api/window";
import React from "react";
import ReactDOM from "react-dom/client";
import { HashRouter } from "react-router-dom";
import App from "./App";
import "./assets/global.css";
import Hud from "./components/Hud";

// Both windows share one bundle and one HTML entry; the label decides which
// root component mounts. Simpler than a second Vite entry point, and the HUD is
// small enough that the shared bundle costs nothing meaningful.
const isHud = getCurrentWindow().label === "hud";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {isHud ? (
      <Hud />
    ) : (
      <HashRouter>
        <App />
      </HashRouter>
    )}
  </React.StrictMode>,
);

import React from "react";
import ReactDOM from "react-dom/client";
import { SettingsApp } from "./SettingsApp";
import { Recover } from "../Recover";
import { reportUncaught } from "../errors";
import "../styles/tokens.css";
import "./settings.css";

reportUncaught("settings");

// Development only: outside Tauri (a plain browser on the dev server), fake
// the backend so the page can be previewed. Stripped from release builds.
if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
  const { mockIPC, mockWindows } = await import("@tauri-apps/api/mocks");
  const { DEFAULT_SETTINGS } = await import("../ipc/settings");
  mockWindows("settings");
  mockIPC((cmd) => (cmd === "settings_get" ? DEFAULT_SETTINGS : cmd === "settings_monitors" ? [] : null));
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Recover where="settings">
      <SettingsApp />
    </Recover>
  </React.StrictMode>,
);

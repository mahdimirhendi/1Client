import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ApprovalPanel } from "./components/ApprovalPanel";
import { initAppearance } from "./lib/theme";
import "./styles/tokens.css";
import "./styles/app.css";

initAppearance();

/** This window: "main", or "approve-…" for a command-line approval panel (`?window=` in a browser). */
const label = isTauri() ? getCurrentWebviewWindow().label : (new URLSearchParams(location.search).get("window") ?? "main");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{label.startsWith("approve-") ? <ApprovalPanel label={label} /> : <App />}</React.StrictMode>,
);

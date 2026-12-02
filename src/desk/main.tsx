import React from "react";
import ReactDOM from "react-dom/client";
import { DeskWidget } from "./DeskWidget";
import { reportUncaught } from "../errors";
import "../styles/tokens.css";

reportUncaught("widget");

const params = new URLSearchParams(location.search);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <DeskWidget kind={params.get("kind") ?? "clock"} />
  </React.StrictMode>,
);

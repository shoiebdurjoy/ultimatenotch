import React from "react";
import ReactDOM from "react-dom/client";
import { Dock } from "./Dock";
import { reportUncaught } from "../errors";
import "../styles/tokens.css";

reportUncaught("dock");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Dock />
  </React.StrictMode>,
);

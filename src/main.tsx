import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles.css";
import { maybeSelfTest } from "./selftest";

// On macOS an Esc the web view does not claim goes to the window, which leaves full screen. JetBrains never does that,
// so mark every Esc as handled. Registered first, on the capture phase, so it covers inputs, dialogs and the terminal;
// it only sets defaultPrevented, so our own and CodeMirror's Esc handling still run.
window.addEventListener("keydown", (e) => { if (e.key === "Escape") e.preventDefault(); }, true);
ReactDOM.createRoot(document.getElementById("root")!).render(<React.StrictMode><App /></React.StrictMode>);

setTimeout(() => { maybeSelfTest(); }, 800);

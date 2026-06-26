import React from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { ToastProvider } from "./components/toast";
// Self-hosted fonts (bundled by Vite into dist) — the app stays strictly offline,
// no Google Fonts CDN. Inter for the UI; Newsreader (serif, incl. Greek) for
// headlines + numerals, with its italic face for titles/emphasis.
import "@fontsource-variable/inter";
import "@fontsource-variable/newsreader";
import "@fontsource-variable/newsreader/standard-italic.css";
import "./styles/global.css";

const el = document.getElementById("root");
if (el) {
  createRoot(el).render(
    <React.StrictMode>
      <ToastProvider>
        <App />
      </ToastProvider>
    </React.StrictMode>,
  );
}

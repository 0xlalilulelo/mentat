import React from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { ToastProvider } from "./components/toast";
// Self-hosted fonts (bundled by Vite into dist) — the app stays strictly offline,
// no Google Fonts CDN. Inter for the UI; Newsreader (serif, latin only) for
// headlines + numerals, with its italic face for titles/emphasis. Newsreader has
// no Greek coverage, so Gentium Book Plus (SIL OFL) supplies the Greek +
// polytonic Greek-Extended ranges — vocabulary card faces (Impl. Update v1.5,
// CR-7). Only the Greek subsets are imported; Latin stays Newsreader.
import "@fontsource-variable/inter";
import "@fontsource-variable/newsreader";
import "@fontsource-variable/newsreader/standard-italic.css";
import "@fontsource/gentium-book-plus/greek-400.css";
import "@fontsource/gentium-book-plus/greek-700.css";
import "@fontsource/gentium-book-plus/greek-ext-400.css";
import "@fontsource/gentium-book-plus/greek-ext-700.css";
import "@fontsource/gentium-book-plus/greek-400-italic.css";
import "@fontsource/gentium-book-plus/greek-ext-400-italic.css";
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

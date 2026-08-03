import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { onThemeChange, resolvedTheme, toggleTheme, type ResolvedTheme } from "../lib/theme";

// Custom title bar for the frameless window (decorations: false), styled to match
// the Scholarly Instrument theme. The drag region moves the window; the controls
// minimize / maximize / close it. Window edges are restored as resize grips below
// (frameless windows lose native edge-resize on Windows — tauri #8519).

const appWindow = getCurrentWindow();

function MinIcon() {
  return (
    <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true">
      <line x1="1" y1="5.5" x2="10" y2="5.5" stroke="currentColor" strokeWidth="1" />
    </svg>
  );
}
function MaxIcon({ maximized }: { maximized: boolean }) {
  return maximized ? (
    <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1">
      <rect x="1.5" y="3" width="6" height="6" />
      <path d="M3.5 3V1.5H9.5V7.5H8" />
    </svg>
  ) : (
    <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1">
      <rect x="1.5" y="1.5" width="8" height="8" />
    </svg>
  );
}
function CloseIcon() {
  return (
    <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true" stroke="currentColor" strokeWidth="1.1">
      <line x1="1.5" y1="1.5" x2="9.5" y2="9.5" />
      <line x1="9.5" y1="1.5" x2="1.5" y2="9.5" />
    </svg>
  );
}
// Counterchanged square — an engraved mark for the two themes (Brand §05: 90°
// angles, no circles, currentColor).
function ThemeIcon() {
  return (
    <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true">
      <rect x="1.5" y="1.5" width="8" height="8" fill="none" stroke="currentColor" strokeWidth="1" />
      <path d="M5.5 2H9V9H5.5Z" fill="currentColor" stroke="none" />
    </svg>
  );
}

// Always-visible light/dark toggle: flips the theme as an explicit choice and
// stays in sync with Settings → Appearance via the shared theme event.
function ThemeToggle() {
  const [theme, setTheme] = useState<ResolvedTheme>(() => resolvedTheme());
  useEffect(() => onThemeChange(() => setTheme(resolvedTheme())), []);
  const next = theme === "dark" ? "light" : "dark";
  const label = `Switch to ${next} theme`;
  return (
    <button className="win-btn" aria-label={label} title={label} onClick={toggleTheme}>
      <ThemeIcon />
    </button>
  );
}

export function TitleBar() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    const sync = () => void appWindow.isMaximized().then(setMaximized).catch(() => {});
    sync();
    appWindow
      .onResized(sync)
      .then((u) => {
        unlisten = u;
      })
      .catch(() => {});
    return () => unlisten?.();
  }, []);

  return (
    <div className="titlebar">
      <div className="titlebar-brand">MENTAT</div>
      <div className="titlebar-drag" data-tauri-drag-region />
      <div className="win-controls">
        <ThemeToggle />
        <button className="win-btn" aria-label="Minimize" onClick={() => void appWindow.minimize()}>
          <MinIcon />
        </button>
        <button
          className="win-btn"
          aria-label={maximized ? "Restore" : "Maximize"}
          onClick={() => void appWindow.toggleMaximize()}
        >
          <MaxIcon maximized={maximized} />
        </button>
        <button className="win-btn win-close" aria-label="Close" onClick={() => void appWindow.close()}>
          <CloseIcon />
        </button>
      </div>
    </div>
  );
}

type Dir = "North" | "South" | "East" | "West" | "NorthEast" | "NorthWest" | "SouthEast" | "SouthWest";
const RESIZERS: { cls: string; dir: Dir }[] = [
  { cls: "rz-n", dir: "North" },
  { cls: "rz-s", dir: "South" },
  { cls: "rz-e", dir: "East" },
  { cls: "rz-w", dir: "West" },
  { cls: "rz-ne", dir: "NorthEast" },
  { cls: "rz-nw", dir: "NorthWest" },
  { cls: "rz-se", dir: "SouthEast" },
  { cls: "rz-sw", dir: "SouthWest" },
];

// Transparent grips along the window edges/corners that drive native resizing.
export function WindowResizers() {
  return (
    <>
      {RESIZERS.map((r) => (
        <div
          key={r.cls}
          className={`rz ${r.cls}`}
          onMouseDown={(e) => {
            if (e.button === 0) void appWindow.startResizeDragging(r.dir);
          }}
        />
      ))}
    </>
  );
}

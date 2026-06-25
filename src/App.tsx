import { useEffect, useState } from "react";
import * as api from "./api";
import Today from "./screens/Today";
import Review from "./screens/Review";
import Curriculum from "./screens/Curriculum";
import Library from "./screens/Library";
import Palaces from "./screens/Palaces";
import Train from "./screens/Train";
import Progress from "./screens/Progress";
import Settings from "./screens/Settings";

type View =
  | "today"
  | "review"
  | "curriculum"
  | "library"
  | "palaces"
  | "train"
  | "progress"
  | "settings";

interface NavDef {
  id: View;
  label: string;
  icon: string;
}

const NAV: NavDef[] = [
  { id: "today", label: "Today", icon: "◎" },
  { id: "review", label: "Review", icon: "↻" },
  { id: "curriculum", label: "Curriculum", icon: "❏" },
  { id: "library", label: "Library", icon: "▤" },
  { id: "palaces", label: "Palaces", icon: "◇" },
  { id: "train", label: "Train", icon: "▲" },
  { id: "progress", label: "Progress", icon: "▦" },
  { id: "settings", label: "Settings", icon: "⚙" },
];

export default function App() {
  const [view, setView] = useState<View>("today");
  const [dueBadge, setDueBadge] = useState<number>(0);
  const [vaultPath, setVaultPath] = useState<string>("");

  // Refresh the review badge on navigation; refresh vault path once.
  useEffect(() => {
    api
      .reviewQueue()
      .then((q) => setDueBadge(q.dueCount + q.newCount))
      .catch(() => setDueBadge(0));
  }, [view]);

  useEffect(() => {
    api
      .vaultInfo()
      .then((v) => setVaultPath(v.path))
      .catch(() => {});
  }, []);

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark" />
          <div>
            <div className="brand-name">MENTAT</div>
            <div className="brand-sub">learning engine</div>
          </div>
        </div>
        {NAV.map((n) => (
          <button
            key={n.id}
            className={`nav-item ${view === n.id ? "active" : ""}`}
            onClick={() => setView(n.id)}
          >
            <span className="ico">{n.icon}</span>
            {n.label}
            {n.id === "review" && dueBadge > 0 && <span className="nav-badge">{dueBadge}</span>}
          </button>
        ))}
        <div className="sidebar-foot">{vaultPath && <>vault · {vaultPath}</>}</div>
      </aside>

      <main className="content">
        {view === "today" && <Today onNavigate={setView} />}
        {view === "review" && <Review onDone={() => setView("today")} />}
        {view === "curriculum" && <Curriculum />}
        {view === "library" && <Library />}
        {view === "palaces" && <Palaces />}
        {view === "train" && <Train />}
        {view === "progress" && <Progress />}
        {view === "settings" && <Settings />}
      </main>
    </div>
  );
}

export type { View };

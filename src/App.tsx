import { useEffect, useState } from "react";
import * as api from "./api";
import type { GeneratedSession, Resource, SearchHit } from "./api/types";
import { Reader } from "./components/Reader";
import Today from "./screens/Today";
import Review from "./screens/Review";
import Curriculum from "./screens/Curriculum";
import Library from "./screens/Library";
import type { LibTab } from "./screens/Library";
import Palaces from "./screens/Palaces";
import Train from "./screens/Train";
import Progress from "./screens/Progress";
import Settings from "./screens/Settings";
import Welcome from "./screens/Welcome";
import { SearchOverlay } from "./components/SearchOverlay";
import { TitleBar, WindowResizers } from "./components/TitleBar";
import { confirmLeave } from "./lib/unsavedGuard";
import { NAV, type View } from "./lib/nav";
import {
  dismissWelcome,
  isWelcomeDismissed,
  resetWelcome,
  shouldShowWelcome,
} from "./lib/onboarding";

// A generated session handed from Today's forward engine to the Train logger so
// "one-tap start" opens the prefilled logger (PRD v1.2 §6.1, §6.6 CR-5).
interface TrainFocus {
  title: string;
  moduleId: number | null;
  templateId: number | null;
  generated: GeneratedSession;
}

// A deck-scoped review session handed from Today's vocab step (Impl. Update
// v1.5, CR-6/CR-7): Review serves only this deck until the user navigates away.
interface ReviewFocus {
  deckId: number;
  label: string;
}

export default function App() {
  const [view, setView] = useState<View>("today");
  const [dueBadge, setDueBadge] = useState<number>(0);
  const [vaultPath, setVaultPath] = useState<string>("");
  const [searchOpen, setSearchOpen] = useState(false);
  // First-run welcome page: shown once, on a vault that has not been used yet.
  const [welcome, setWelcome] = useState(false);
  const [libraryFocus, setLibraryFocus] = useState<{ tab: LibTab; id?: number } | undefined>();
  const [trainFocus, setTrainFocus] = useState<TrainFocus | undefined>();
  const [reviewFocus, setReviewFocus] = useState<ReviewFocus | undefined>();
  // The in-app reader is a full-screen overlay launchable from any screen (Today's
  // "Read", Library, search). It sits above the whole app and closes back to it.
  const [readerResource, setReaderResource] = useState<Resource | null>(null);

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

  useEffect(() => {
    api
      .curriculumStats()
      .then((st) =>
        setWelcome(
          shouldShowWelcome({ dismissed: isWelcomeDismissed(localStorage), cards: st.cards }),
        ),
      )
      .catch(() => setWelcome(false));
  }, []);

  // Global search shortcut (Ctrl/Cmd-K).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearchOpen((o) => !o);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Every way of leaving the current surface goes through the unsaved-edits
  // check, so a half-written note is never dropped by a stray click.
  const guarded =
    <A extends unknown[]>(go: (...args: A) => void) =>
    async (...args: A): Promise<void> => {
      if (await confirmLeave()) go(...args);
    };

  const closeWelcome = () => {
    dismissWelcome(localStorage);
    setWelcome(false);
  };

  const navTo = guarded((v: View) => {
    closeWelcome();
    setView(v);
    setLibraryFocus(undefined);
    setTrainFocus(undefined);
    setReviewFocus(undefined);
  });

  // Settings → About: show the welcome page again.
  const reopenWelcome = () => {
    resetWelcome(localStorage);
    setWelcome(true);
  };

  // Today → Train: open the logger prefilled with a generated session.
  const startGenerated = guarded((focus: TrainFocus) => {
    setTrainFocus(focus);
    setView("train");
  });

  // Today → Review: open a session scoped to one deck (the vocab step's deck).
  const startReview = guarded((focus: ReviewFocus) => {
    setReviewFocus(focus);
    setView("review");
  });

  // Today → Reader: open the in-app reader for a resource (resumes last position).
  const openReader = (resource: Resource) => setReaderResource(resource);

  // Today → Library: focus a resource so the user can link/acquire its file.
  const linkResourceFile = guarded((resourceId: number) => {
    setLibraryFocus({ tab: "reading", id: resourceId });
    setView("library");
  });

  // Deep-link a search hit to the surface that owns it.
  const onSearchNavigate = guarded((hit: SearchHit) => {
    closeWelcome();
    if (hit.entityType === "note") {
      setLibraryFocus({ tab: "notes", id: hit.entityId });
      setView("library");
    } else if (hit.entityType === "resource") {
      setLibraryFocus({ tab: "reading", id: hit.entityId });
      setView("library");
    } else {
      // Cards aren't individually openable; the review session is their home.
      setView("review");
    }
  });

  return (
    <div className="root-shell">
      <TitleBar />
      <div className="app">
      <aside className="sidebar">
        <button className="nav-search" onClick={() => setSearchOpen(true)}>
          <span className="ico">⌕</span>
          Search
          <span className="nav-kbd">Ctrl K</span>
        </button>
        {NAV.map((n) => (
          <button
            key={n.id}
            className={`nav-item ${!welcome && view === n.id ? "active" : ""}`}
            onClick={() => navTo(n.id)}
          >
            <span className="ico">{n.icon}</span>
            {n.label}
            {n.id === "review" && dueBadge > 0 && <span className="nav-badge">{dueBadge}</span>}
          </button>
        ))}
        <div className="sidebar-foot">{vaultPath && <>vault · {vaultPath}</>}</div>
      </aside>

      <main className="content">
        {welcome ? (
          <Welcome
            vaultPath={vaultPath}
            onDone={(goTo) => {
              closeWelcome();
              if (goTo) setView(goTo);
            }}
          />
        ) : (
          <>
          {view === "today" && (
            <Today
              onNavigate={navTo}
              onStartGenerated={startGenerated}
              onStartReview={startReview}
              onOpenReader={openReader}
              onLinkFile={linkResourceFile}
            />
          )}
          {view === "review" && <Review focus={reviewFocus} onDone={() => setView("today")} />}
          {view === "curriculum" && <Curriculum onOpenReader={openReader} />}
          {view === "library" && <Library focus={libraryFocus} />}
          {view === "palaces" && <Palaces />}
          {view === "train" && <Train focus={trainFocus} onNavigate={navTo} />}
          {view === "progress" && <Progress />}
          {view === "settings" && <Settings onShowWelcome={reopenWelcome} />}
          </>
        )}
      </main>

      </div>

      {searchOpen && (
        <SearchOverlay onClose={() => setSearchOpen(false)} onNavigate={onSearchNavigate} />
      )}
      {readerResource && (
        <Reader resource={readerResource} onClose={() => setReaderResource(null)} />
      )}
      <WindowResizers />
    </div>
  );
}

export type { View, TrainFocus, ReviewFocus };

import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import * as api from "../api";
import type { SearchHit } from "../api/types";

interface SearchOverlayProps {
  onClose: () => void;
  onNavigate: (hit: SearchHit) => void;
}

// A global, app-wide search affordance (PRD §6.10) over the FTS5-backed `search`
// command. Opened from the sidebar or Ctrl/Cmd-K; selecting a hit deep-links to
// the owning surface.
export function SearchOverlay({ onClose, onNavigate }: SearchOverlayProps) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    if (query.trim() === "") {
      setHits([]);
      return;
    }
    let live = true;
    const h = setTimeout(() => {
      api
        .search(query, null)
        .then((r) => {
          if (live) {
            setHits(r);
            setActive(0);
          }
        })
        .catch(() => live && setHits([]));
    }, 110);
    return () => {
      live = false;
      clearTimeout(h);
    };
  }, [query]);

  const choose = (hit: SearchHit) => {
    onNavigate(hit);
    onClose();
  };

  const onKey = (e: ReactKeyboardEvent) => {
    if (e.key === "Escape") {
      onClose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((a) => Math.min(a + 1, hits.length - 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => Math.max(a - 1, 0));
    } else if (e.key === "Enter" && hits[active]) {
      e.preventDefault();
      choose(hits[active]);
    }
  };

  return (
    <div className="overlay-backdrop" onClick={onClose}>
      <div className="search-overlay" onClick={(e) => e.stopPropagation()} onKeyDown={onKey}>
        <input
          ref={inputRef}
          className="search-input"
          type="search"
          placeholder="Search notes, resources, and cards…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <div className="search-results">
          {query.trim() !== "" && hits.length === 0 && <div className="empty">No matches.</div>}
          {hits.map((h, i) => (
            <button
              key={`${h.entityType}-${h.entityId}`}
              className={`search-hit ${i === active ? "active" : ""}`}
              onMouseEnter={() => setActive(i)}
              onClick={() => choose(h)}
            >
              <span className={`hit-badge hit-${h.entityType}`}>{h.entityType}</span>
              <span className="hit-title truncate">{h.title}</span>
              {h.snippet && <span className="hit-snippet truncate">{h.snippet}</span>}
            </button>
          ))}
        </div>
        <div className="search-foot muted">↑↓ move · Enter open · Esc close</div>
      </div>
    </div>
  );
}

import type { TrackFilter, TrackSummary } from "../../lib/curriculumView";
import { filterTracks, trackCounts } from "../../lib/curriculumView";

const FILTERS: { id: TrackFilter; label: string }[] = [
  { id: "active", label: "Active" },
  { id: "all", label: "All" },
  { id: "archived", label: "Archived" },
];

const EMPTY: Record<TrackFilter, string> = {
  active: "No track is active. Open All and start one.",
  all: "No tracks yet.",
  archived: "Nothing archived. Archiving a track hides it from Today and keeps its data.",
};

const STATE_WORD: Record<TrackSummary["state"], string | null> = {
  active: null,
  queued: "Queued",
  done: "Finished",
  archived: "Archived",
};

interface TrackOverviewProps {
  summaries: TrackSummary[];
  filter: TrackFilter;
  onFilter: (filter: TrackFilter) => void;
  selected: number | null;
  onSelect: (trackId: number) => void;
}

/** Every track in one compact list: where it stands and what comes next. */
export function TrackOverview({ summaries, filter, onFilter, selected, onSelect }: TrackOverviewProps) {
  const counts = trackCounts(summaries);
  const rows = filterTracks(summaries, filter);

  return (
    <>
      <div className="cv-bar">
        <span className="cv-label">Tracks</span>
        <div className="cv-chips" role="group" aria-label="Filter tracks">
          {FILTERS.map((f) => (
            <button
              type="button"
              key={f.id}
              className={`cv-chip ${filter === f.id ? "on" : ""}`}
              aria-pressed={filter === f.id}
              onClick={() => onFilter(f.id)}
            >
              {f.label}
              <span className="cv-num">{counts[f.id]}</span>
            </button>
          ))}
        </div>
      </div>

      <div className="cv-tracks">
        {rows.length === 0 && <p className="cv-tracks-empty">{EMPTY[filter]}</p>}
        {rows.map((t) => {
          const word = STATE_WORD[t.state];
          return (
            <button
              type="button"
              key={t.id}
              className={`cv-track ${selected === t.id ? "sel" : ""} ${t.state === "active" ? "" : "idle"}`}
              aria-current={selected === t.id ? "true" : undefined}
              onClick={() => onSelect(t.id)}
            >
              <span className="cv-track-name">{t.name}</span>
              <span className="cv-track-next">{t.next}</span>
              <span className="cv-track-bar">
                {word ? (
                  <span className="cv-state">{word}</span>
                ) : (
                  <span className="cv-progress" aria-hidden="true">
                    <i style={{ width: `${t.percent}%` }} />
                  </span>
                )}
              </span>
              <span className="cv-track-count">
                <span className="cv-num">
                  {t.booksDone} / {t.booksTotal}
                </span>{" "}
                {t.booksTotal === 1 ? "book" : "books"}
              </span>
            </button>
          );
        })}
      </div>
    </>
  );
}

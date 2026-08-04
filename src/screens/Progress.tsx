import { useState } from "react";
import * as api from "../api";
import type { HeatDay, MasteryAssessment, SeriesPoint, TrackTile } from "../api/types";
import { MASTERY_TIERS, STATE_LABEL } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { LineChart } from "../components/Chart";
import { Empty, ErrorBanner, Panel, Pill, Spinner, Stat } from "../components/ui";

interface Cell {
  date: string | null;
  count: number;
}

function localKey(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(
    d.getDate(),
  ).padStart(2, "0")}`;
}

function buildHeat(counts: Record<string, number>): Cell[] {
  const days = 119;
  const start = new Date();
  start.setDate(start.getDate() - (days - 1));
  const cells: Cell[] = [];
  for (let i = 0; i < start.getDay(); i++) cells.push({ date: null, count: 0 });
  for (let i = 0; i < days; i++) {
    const d = new Date(start);
    d.setDate(start.getDate() + i);
    const key = localKey(d);
    cells.push({ date: key, count: counts[key] ?? 0 });
  }
  return cells;
}

// The 30-day due forecast (v1.7 CR-3) as a dense series: the backend sends only
// days with due cards; the chart needs the quiet days at zero too.
function forecastSeries(forecast: HeatDay[]): SeriesPoint[] {
  const counts = Object.fromEntries(forecast.map((f) => [f.date, f.count]));
  const out: SeriesPoint[] = [];
  const d = new Date();
  for (let i = 0; i < 30; i++) {
    const key = localKey(d);
    out.push({ date: key, value: counts[key] ?? 0 });
    d.setDate(d.getDate() + 1);
  }
  return out;
}

function heatColor(count: number): string {
  // Theme-owned intensity ramp (--heat-1..4): ink on paper in Arena Discipline
  // Light, muted gold on obsidian in Dark.
  if (count <= 0) return "var(--bg-3)";
  if (count < 3) return "var(--heat-1)";
  if (count < 6) return "var(--heat-2)";
  if (count < 12) return "var(--heat-3)";
  return "var(--heat-4)";
}

export default function Progress() {
  const stats = useAsync(() => api.progressStats(), []);
  const dash = useAsync(() => api.dashboard(), []);
  const [openTrack, setOpenTrack] = useState<number | null>(null);

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Progress</h1>
          <div className="subtitle">Retention over accumulation.</div>
        </div>
      </div>

      {stats.loading && <Spinner label="Computing progress…" />}
      {stats.error && <ErrorBanner message={stats.error} onRetry={stats.reload} />}

      {stats.data && (
        <div className="grid grid-4" style={{ marginBottom: 18 }}>
          <Stat
            accent
            value={`${Math.round(stats.data.retentionRate * 100)}%`}
            label="30-day retention"
            hint="non-Again on mature cards"
          />
          <Stat value={stats.data.totalReviews} label="Total reviews" hint={`${stats.data.reviewsToday} today`} />
          <Stat value={stats.data.cardsTotal} label="Cards" />
          <Stat
            value={stats.data.sessionsTotal}
            label="Sessions"
            hint={`${stats.data.sessionsThisWeek} this week`}
          />
        </div>
      )}

      {/* ---- Review forecast (v1.7 CR-3) ---- */}
      {stats.data && (
        <Panel title="Review forecast — next 30 days">
          <LineChart points={forecastSeries(stats.data.forecast)} yZero format={(n) => `${Math.round(n)}`} />
          <div className="muted" style={{ fontSize: 12, marginTop: 6 }}>
            Cards coming due each day; anything overdue counts as today.
          </div>
        </Panel>
      )}

      {/* ---- Cross-domain tiles (PRD §6.7) ---- */}
      <Panel title="Tracks">
        {dash.loading && <Spinner />}
        {dash.error && <ErrorBanner message={dash.error} onRetry={dash.reload} />}
        {dash.data && dash.data.tiles.length === 0 && <Empty>No tracks yet.</Empty>}
        {dash.data && dash.data.tiles.length > 0 && (
          <div className="grid grid-3">
            {dash.data.tiles.map((t) => (
              <TrackTileCard
                key={t.trackId}
                tile={t}
                open={openTrack === t.trackId}
                onToggle={() => setOpenTrack(openTrack === t.trackId ? null : t.trackId)}
              />
            ))}
          </div>
        )}
      </Panel>

      {openTrack !== null && <TrackMasteryDetail trackId={openTrack} />}

      {/* ---- Progression charts (PRD §6.7) ---- */}
      {dash.data && (
        <div className="grid grid-2">
          <Panel title="Mature cards over time">
            <LineChart points={dash.data.series.cardsMastered} yZero format={(n) => `${Math.round(n)}`} />
            <div className="muted" style={{ fontSize: 12, marginTop: 6 }}>
              Cards now well-retained, by the day they were introduced.
            </div>
          </Panel>
          <Panel title="Review accuracy (weekly)">
            <LineChart
              points={dash.data.series.accuracyTrend}
              color="var(--good)"
              format={(n) => `${Math.round(n * 100)}%`}
              yZero
            />
            <div className="muted" style={{ fontSize: 12, marginTop: 6 }}>
              Share of non-Again grades on mature cards.
            </div>
          </Panel>
        </div>
      )}

      {dash.data && dash.data.series.estOneRm.length > 0 && (
        <Panel title="Estimated 1RM (best per day)">
          <LineChart points={dash.data.series.estOneRm} color="var(--warn)" format={(n) => `${Math.round(n)}`} />
          <div className="muted" style={{ fontSize: 12, marginTop: 6 }}>
            Heaviest estimated one-rep-max logged each training day (Epley).
          </div>
        </Panel>
      )}

      <Panel title="Activity — last 17 weeks">
        {!stats.data || stats.data.heatmap.length === 0 ? (
          <Empty>No activity yet. Reviews and sessions will appear here.</Empty>
        ) : (
          <Heatmap counts={Object.fromEntries(stats.data.heatmap.map((h) => [h.date, h.count]))} />
        )}
      </Panel>

      {stats.data && (
        <Panel title="Cards by state">
          {stats.data.cardsByState.length === 0 ? (
            <Empty>No cards yet.</Empty>
          ) : (
            <div className="grid grid-4">
              {stats.data.cardsByState.map((s) => (
                <Stat key={s.state} value={s.count} label={STATE_LABEL[s.state] ?? `State ${s.state}`} />
              ))}
            </div>
          )}
        </Panel>
      )}
    </>
  );
}

function Heatmap({ counts }: { counts: Record<string, number> }) {
  const cells = buildHeat(counts);
  return (
    <div className="heatmap">
      {cells.map((c, i) => (
        <div
          key={i}
          className="heat-cell"
          title={c.date ? `${c.date}: ${c.count}` : ""}
          style={{ background: c.date ? heatColor(c.count) : "transparent" }}
        />
      ))}
    </div>
  );
}

function TrackTileCard({
  tile,
  open,
  onToggle,
}: {
  tile: TrackTile;
  open: boolean;
  onToggle: () => void;
}) {
  const tier = MASTERY_TIERS[Math.round(tile.avgMastery)] ?? "Novice";
  return (
    <button className={`tile ${open ? "tile-open" : ""}`} onClick={onToggle}>
      <div className="tile-title">{tile.trackName}</div>
      <div className="tile-row">
        <span>
          {tile.modulesDone}/{tile.modulesTotal} modules
        </span>
        {tile.dueCount > 0 && <Pill tone="accent">{tile.dueCount} due</Pill>}
      </div>
      <div className="tile-meta">
        <span>{tier}</span>
        <span>
          {tile.cardsMature}/{tile.cardsTotal} mature
        </span>
        <span>{tile.sessionsTotal} sessions</span>
      </div>
    </button>
  );
}

function TrackMasteryDetail({ trackId }: { trackId: number }) {
  const { data, error, loading, reload } = useAsync<MasteryAssessment[]>(
    () => api.trackMastery(trackId),
    [trackId],
  );
  return (
    <Panel title="Mastery detail">
      {loading && <Spinner />}
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {data && data.length === 0 && <Empty>No modules in this track.</Empty>}
      {data && (
        <div className="list">
          {data.map((a) => (
            <div key={a.moduleId} className="list-item" style={{ cursor: "default" }}>
              <Pill tone={a.computedTier >= 3 ? "done" : a.computedTier >= 1 ? "active" : undefined}>
                {a.tierName}
              </Pill>
              <div className="grow">
                <div className="sub">{a.rule}</div>
                <div className="muted" style={{ fontSize: 11 }}>
                  {a.nextHint}
                </div>
              </div>
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}

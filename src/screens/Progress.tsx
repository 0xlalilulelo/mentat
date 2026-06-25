import * as api from "../api";
import { STATE_LABEL } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { Empty, ErrorBanner, Panel, Spinner, Stat } from "../components/ui";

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

function heatColor(count: number): string {
  if (count <= 0) return "var(--bg-3)";
  const alpha = count < 3 ? 0.3 : count < 6 ? 0.5 : count < 12 ? 0.75 : 1;
  return `rgba(129, 140, 245, ${alpha})`;
}

export default function Progress() {
  const { data, error, loading, reload } = useAsync(() => api.progressStats(), []);

  if (loading) return <Spinner label="Computing progress…" />;
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <Empty>No data.</Empty>;

  const counts: Record<string, number> = {};
  for (const h of data.heatmap) counts[h.date] = h.count;
  const cells = buildHeat(counts);

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Progress</h1>
          <div className="subtitle">Retention over accumulation.</div>
        </div>
      </div>

      <div className="grid grid-4" style={{ marginBottom: 18 }}>
        <Stat accent value={`${Math.round(data.retentionRate * 100)}%`} label="30-day retention" hint="non-Again on mature cards" />
        <Stat value={data.totalReviews} label="Total reviews" hint={`${data.reviewsToday} today`} />
        <Stat value={data.cardsTotal} label="Cards" />
        <Stat value={data.sessionsTotal} label="Sessions" hint={`${data.sessionsThisWeek} this week`} />
      </div>

      <Panel title="Activity — last 17 weeks">
        {data.heatmap.length === 0 ? (
          <Empty>No activity yet. Reviews and sessions will appear here.</Empty>
        ) : (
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
        )}
      </Panel>

      <Panel title="Cards by state">
        {data.cardsByState.length === 0 ? (
          <Empty>No cards yet.</Empty>
        ) : (
          <div className="grid grid-4">
            {data.cardsByState.map((s) => (
              <Stat key={s.state} value={s.count} label={STATE_LABEL[s.state] ?? `State ${s.state}`} />
            ))}
          </div>
        )}
      </Panel>
    </>
  );
}

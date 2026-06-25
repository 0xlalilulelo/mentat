import * as api from "../api";
import type { View } from "../App";
import { useAsync } from "../lib/useAsync";
import { Panel, Stat, Btn, Spinner, ErrorBanner, Empty } from "../components/ui";

export default function Today({ onNavigate }: { onNavigate: (v: View) => void }) {
  const { data, error, loading, reload } = useAsync(() => api.todaySummary(), []);

  if (loading) return <Spinner label="Reading today…" />;
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <Empty>Nothing yet.</Empty>;

  const reviewCount = data.dueCount + data.newAvailable;
  const consistency = Math.round(data.consistencyRate * 100);

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Today</h1>
          <div className="subtitle">One clear thing at a time.</div>
        </div>
      </div>

      <div className="grid grid-4" style={{ marginBottom: 18 }}>
        <Stat
          accent
          value={reviewCount}
          label="Due to review"
          hint={`≈ ${data.estimatedMinutes} min · ${data.newAvailable} new`}
        />
        <Stat value={`${data.streakDays}🔥`} label="Day streak" hint={`${consistency}% of last 30 days`} />
        <Stat value={data.reviewsToday} label="Reviews done today" />
        <Stat value={data.sessionsToday} label="Sessions logged today" />
      </div>

      <Panel title="Your next move">
        <div className="col" style={{ gap: 16 }}>
          <div className="row spread">
            <div>
              <div style={{ fontSize: 17, fontWeight: 600 }}>
                {reviewCount > 0 ? `${reviewCount} cards are ready` : "No reviews due — you're current"}
              </div>
              <div className="muted">
                {reviewCount > 0
                  ? "Time-boxed; you can split it across the day."
                  : "Knowledge resurfaces before it's forgotten."}
              </div>
            </div>
            <Btn variant="primary" disabled={reviewCount === 0} onClick={() => onNavigate("review")}>
              Start review
            </Btn>
          </div>

          {data.nextStep && (
            <div className="row spread" style={{ borderTop: "1px solid var(--line)", paddingTop: 16 }}>
              <div>
                <div className="muted" style={{ fontSize: 12 }}>
                  NEXT STEP · {data.nextStep.trackName}
                </div>
                <div style={{ fontSize: 16, fontWeight: 500 }}>{data.nextStep.label}</div>
              </div>
              <Btn variant="subtle" onClick={() => onNavigate("curriculum")}>
                Open in curriculum
              </Btn>
            </div>
          )}
        </div>
      </Panel>

      <Panel
        title="Suggested sessions"
        action={
          <Btn variant="ghost" onClick={() => onNavigate("train")}>
            All routines
          </Btn>
        }
      >
        {data.suggestedSessions.length === 0 ? (
          <Empty>No routines yet. Create one under Train.</Empty>
        ) : (
          <div className="list">
            {data.suggestedSessions.map((s) => (
              <div key={s.templateId} className="list-item" onClick={() => onNavigate("train")}>
                <span className="dot" />
                <div className="grow">
                  <div className="title">{s.name}</div>
                  <div className="sub">
                    {s.domain}
                    {s.trackName ? ` · ${s.trackName}` : ""}
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </Panel>
    </>
  );
}

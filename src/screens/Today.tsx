import * as api from "../api";
import type { View } from "../App";
import type { DurabilityStatus, ResurfacedHighlight } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Panel, Stat, Btn, Spinner, ErrorBanner, Empty } from "../components/ui";

export default function Today({ onNavigate }: { onNavigate: (v: View) => void }) {
  const { data, error, loading, reload } = useAsync(() => api.todaySummary(), []);
  const resurfaced = useAsync<ResurfacedHighlight[]>(() => api.resurfacingToday(5), []);
  const durability = useAsync<DurabilityStatus>(() => api.durabilityStatus(), []);
  const toast = useToast();

  if (loading) return <Spinner label="Reading today…" />;
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <Empty>Nothing yet.</Empty>;

  const reviewCount = data.dueCount + data.newAvailable;
  const consistency = Math.round(data.consistencyRate * 100);

  const handled = async (id: number) => {
    try {
      await api.setHighlightProcessed(id, true);
      void resurfaced.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Today</h1>
          <div className="subtitle">One clear thing at a time.</div>
        </div>
      </div>

      {data.catchUp && (
        <div className="catchup-banner">
          <span>
            ◷ Catch-up mode — you've been away {data.daysSinceActive} days. New cards are paused;
            clear the due backlog gently, a little at a time.
          </span>
        </div>
      )}

      {durability.data &&
        durability.data.snapshotCount > 0 &&
        (durability.data.restoreTestDue || durability.data.offsiteDue) && (
          <div className="durability-banner">
            <span>
              ⛉ Durability check due —{" "}
              {durability.data.restoreTestDue ? "test that a backup restores" : ""}
              {durability.data.restoreTestDue && durability.data.offsiteDue ? " and " : ""}
              {durability.data.offsiteDue ? "refresh your off-site copy" : ""}.
            </span>
            <Btn variant="ghost" onClick={() => onNavigate("settings")}>
              Open Settings
            </Btn>
          </div>
        )}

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

      {/* Two-half resurfacing (PRD §6.5): scheduled cards above, random highlights here. */}
      <Panel
        title="Resurfaced highlights"
        action={
          <Btn variant="ghost" onClick={() => onNavigate("library")}>
            Library
          </Btn>
        }
      >
        {resurfaced.loading && <Spinner />}
        {resurfaced.data && resurfaced.data.length === 0 && (
          <Empty>No highlights to resurface. Capture some in Library → Reading.</Empty>
        )}
        <div className="list">
          {(resurfaced.data ?? []).map((rh) => (
            <div key={rh.highlight.id} className="list-item" style={{ cursor: "default", alignItems: "flex-start" }}>
              <div className="grow">
                <div style={{ whiteSpace: "pre-wrap" }}>{rh.highlight.quote}</div>
                {rh.highlight.note && <div className="sub muted">{rh.highlight.note}</div>}
                <div className="muted" style={{ fontSize: 11 }}>{rh.resourceTitle}</div>
              </div>
              <Btn variant="ghost" onClick={() => void handled(rh.highlight.id)}>
                Got it
              </Btn>
            </div>
          ))}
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

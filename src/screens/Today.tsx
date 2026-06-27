import * as api from "../api";
import type { TrainFocus, View } from "../App";
import type {
  DurabilityStatus,
  ForwardItem,
  ForwardPlan,
  ResurfacedHighlight,
} from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Panel, Stat, Btn, Spinner, ErrorBanner, Empty, Pill } from "../components/ui";

interface TodayProps {
  onNavigate: (v: View) => void;
  onStartGenerated: (focus: TrainFocus) => void;
}

export default function Today({ onNavigate, onStartGenerated }: TodayProps) {
  const { data, error, loading, reload } = useAsync(() => api.todaySummary(), []);
  const plan = useAsync<ForwardPlan>(() => api.forwardPlan(), []);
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

  // Hand a generated session to the Train logger (one-tap start, PRD v1.2 §6.1).
  const startItem = (item: ForwardItem) => {
    if (!item.generated) return;
    onStartGenerated({
      title: `${item.trackName} · ${item.generated.title}`,
      moduleId: item.moduleId,
      templateId: item.templateId,
      generated: item.generated,
    });
  };

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Today</h1>
          <div className="subtitle">Your path forward — one move per track scheduled today.</div>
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
        </div>
      </Panel>

      <Panel
        title={`Today's path · ${plan.data?.weekday ?? ""}`}
        action={
          <Btn variant="ghost" onClick={() => onNavigate("curriculum")}>
            Curriculum
          </Btn>
        }
      >
        {plan.loading && <Spinner />}
        {plan.error && <ErrorBanner message={plan.error} onRetry={plan.reload} />}
        {plan.data && plan.data.scheduled.length === 0 && (
          <Empty>No tracks scheduled today. Set module status to “active” in Curriculum.</Empty>
        )}
        <div className="list">
          {(plan.data?.scheduled ?? []).map((item) => (
            <ForwardRow key={item.trackId} item={item} onNavigate={onNavigate} onStart={startItem} />
          ))}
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

    </>
  );
}

// One scheduled track's forward step: a generated session (with computed targets)
// or the next prescribed Unit when the module has no generation rule.
function ForwardRow({
  item,
  onNavigate,
  onStart,
}: {
  item: ForwardItem;
  onNavigate: (v: View) => void;
  onStart: (item: ForwardItem) => void;
}) {
  return (
    <div className="list-item" style={{ cursor: "default", alignItems: "flex-start" }}>
      <div className="grow">
        <div className="muted" style={{ fontSize: 12 }}>
          {item.trackName}
          {item.cadence ? ` · ${item.cadence}` : ""}
        </div>
        <div style={{ fontSize: 15, fontWeight: 500 }}>{item.moduleName ?? "—"}</div>

        {item.generated ? (
          <>
            <div className="sub" style={{ marginTop: 2 }}>
              {item.generated.title}
            </div>
            <div className="list" style={{ marginTop: 6 }}>
              {item.generated.steps.map((s, i) => (
                <div
                  key={i}
                  className="row spread"
                  style={{ cursor: "default", padding: "3px 0", fontSize: 13 }}
                >
                  <span className="grow truncate">{s.exerciseOrStep}</span>
                  {s.target && <Pill tone="accent">{s.target}</Pill>}
                  {s.note && <span className="muted" style={{ fontSize: 11 }}>{s.note}</span>}
                </div>
              ))}
            </div>
          </>
        ) : item.nextUnitLabel ? (
          <div className="sub" style={{ marginTop: 2 }}>
            Next: {item.nextUnitLabel}
          </div>
        ) : (
          <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>
            Module complete — advance it in Curriculum.
          </div>
        )}
      </div>

      {item.generated ? (
        <Btn variant="primary" onClick={() => onStart(item)}>
          Log in Train
        </Btn>
      ) : item.nextUnitLabel ? (
        <Btn variant="subtle" onClick={() => onNavigate("curriculum")}>
          Open
        </Btn>
      ) : null}
    </div>
  );
}

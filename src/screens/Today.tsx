import * as api from "../api";
import type { ReviewFocus, TrainFocus, View } from "../App";
import type {
  DurabilityStatus,
  ForwardItem,
  ForwardPlan,
  Resource,
  ResurfacedHighlight,
} from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { isReadable } from "../components/Reader";
import { Panel, Stat, Btn, Spinner, ErrorBanner, Empty, Pill } from "../components/ui";
import { confirmAction } from "../lib/confirm";

interface TodayProps {
  onNavigate: (v: View) => void;
  onStartGenerated: (focus: TrainFocus) => void;
  onStartReview: (focus: ReviewFocus) => void;
  onOpenReader: (resource: Resource) => void;
  onLinkFile: (resourceId: number) => void;
}

export default function Today({
  onNavigate,
  onStartGenerated,
  onStartReview,
  onOpenReader,
  onLinkFile,
}: TodayProps) {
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

  // Reading = check off the prescribed sub-unit (Impl. Update v1.4, CR-5). The
  // cascade may complete the module and rotate the active set, so refresh both.
  const checkSubunit = async (subunitId: number) => {
    try {
      await api.setSubunitStatus(subunitId, "done");
      void plan.reload();
      reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  // "Read" opens the in-app reader for the step's book, resumed at last position.
  const openRead = async (resourceId: number) => {
    try {
      onOpenReader(await api.getResource(resourceId));
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  // "Done" on a whole-work unit (no sub-units). Completing a linked *book* is a
  // big commitment, so it confirms; a practice step (no resource) is one tap.
  const completeUnit = async (unitId: number, label: string | null, needsConfirm: boolean) => {
    if (needsConfirm && !(await confirmAction(`Mark "${label ?? "this"}" complete?`))) return;
    try {
      await api.updateUnit(unitId, { status: "done" });
      void plan.reload();
      reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Today</h1>
          <div className="subtitle">Your path forward — finish a step and the next one appears.</div>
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
        {/* Digits only — the brand bans emoji on every surface (Brand §05/§06). */}
        <Stat value={data.streakDays} label="Day streak" hint={`${consistency}% of last 30 days`} />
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
        {plan.data && plan.data.allDone && (
          <div
            className="row"
            style={{ gap: 8, marginBottom: 12, color: "var(--accent)", fontWeight: 600 }}
          >
            ✓ Done for today — your next steps are queued below.
          </div>
        )}
        {plan.data && plan.data.scheduled.length === 0 && plan.data.queued.length === 0 && (
          <Empty>Nothing active yet. Add modules in Curriculum — the path activates them for you.</Empty>
        )}
        <div className="list">
          {(plan.data?.scheduled ?? []).map((item) => (
            <ForwardRow
              key={item.trackId}
              item={item}
              onStart={startItem}
              onStartReview={onStartReview}
              onImportPack={() => onNavigate("settings")}
              onCheck={checkSubunit}
              onRead={openRead}
              onLinkFile={onLinkFile}
              onCompleteUnit={completeUnit}
            />
          ))}
        </div>
        {plan.data && plan.data.queued.length > 0 && (
          <div style={{ marginTop: 14 }}>
            <div className="muted" style={{ fontSize: 12, marginBottom: 6, letterSpacing: 0.3 }}>
              NEXT UP
            </div>
            <div className="list">
              {plan.data.queued.map((q) => (
                <div
                  key={q.trackId}
                  className="list-item"
                  style={{ cursor: "default", alignItems: "flex-start", opacity: 0.75 }}
                >
                  <div className="grow">
                    <div className="muted" style={{ fontSize: 12 }}>
                      {q.trackName}
                    </div>
                    <div style={{ fontSize: 14 }}>{q.moduleName ?? "—"}</div>
                    {q.nextUnitLabel && (
                      <div className="sub muted" style={{ marginTop: 2 }}>
                        Next: {q.nextUnitLabel}
                      </div>
                    )}
                  </div>
                  <Pill>Queued</Pill>
                </div>
              ))}
            </div>
          </div>
        )}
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

// A short label for a track's pacing class. Completion tracks (the default) get
// no label; only the clock-paced kinds are worth calling out. Frequency labels
// (the retired "Nx_week") never appear (Impl. Update v1.3, CR-8).
function pacingLabel(pacing: string): string {
  if (pacing === "daily") return "Daily";
  if (pacing === "scheduled") return "Training";
  return "";
}

// One track's forward step: a generated session (with computed targets) or the
// next prescribed Unit when the module has no generation rule.
function ForwardRow({
  item,
  onStart,
  onStartReview,
  onImportPack,
  onCheck,
  onRead,
  onLinkFile,
  onCompleteUnit,
}: {
  item: ForwardItem;
  onStart: (item: ForwardItem) => void;
  onStartReview: (focus: ReviewFocus) => void;
  onImportPack: () => void;
  onCheck: (subunitId: number) => void;
  onRead: (resourceId: number) => void;
  onLinkFile: (resourceId: number) => void;
  onCompleteUnit: (unitId: number, label: string | null, needsConfirm: boolean) => void;
}) {
  const label = pacingLabel(item.pacing);
  const subPct =
    item.subunitTotal > 0 ? Math.round((item.subunitDone / item.subunitTotal) * 100) : 0;
  // Once-per-day kinds (daily / scheduled) don't offer a second attempt once
  // they're done for the day (CR-7); completion steps always reveal the next.
  const clockPaced = item.pacing === "daily" || item.pacing === "scheduled";
  const lockedDone = item.doneToday && clockPaced;
  // Reading affordance: an in-app-readable file → "Read"; a resource with no
  // (readable) file → "Link file"; no resource → a practice step (Done only).
  const readable = isReadable(item.resourceFilePath);
  const hasResource = item.resourceId != null;
  // A vocab step's one-tap action is a deck-scoped review — or, when the deck
  // is empty/missing, importing a pack (Impl. Update v1.5, CR-6).
  const isVocab = item.generated?.kind === "vocab_batch";
  const vocabDeck = item.generated?.deck ?? null;
  // A finished training cycle's action is uploading the next one (v1.6, CR-7).
  const isCycleComplete = item.generated?.kind === "cycle_complete";
  return (
    // A column: header row (title + primary action), then — for generated
    // sessions — the steps list spanning the item's FULL width, so step pills
    // and buttons right-align with the action button above rather than
    // stopping short at the button column's left edge.
    <div
      className="list-item"
      style={{ cursor: "default", flexDirection: "column", alignItems: "stretch", gap: 4 }}
    >
      <div className="row" style={{ alignItems: "flex-start", gap: 10 }}>
      <div className="grow">
        <div className="row" style={{ gap: 6, fontSize: 12 }}>
          <span className="muted">
            {item.trackName}
            {label ? ` · ${label}` : ""}
          </span>
          {item.doneToday && <Pill tone="done">Done today</Pill>}
        </div>
        <div style={{ fontSize: 15, fontWeight: 500 }}>{item.moduleName ?? "—"}</div>

        {item.generated ? (
          <div className="sub" style={{ marginTop: 2 }}>
            {item.generated.title}
          </div>
        ) : item.nextUnitLabel ? (
          <div className="sub" style={{ marginTop: 2 }}>
            Next: {item.nextUnitLabel}
            {item.subunitTotal > 0 && item.nextSubunitLabel && (
              <> — {item.nextSubunitLabel}</>
            )}
            {item.subunitTotal > 0 && (
              <span className="muted" style={{ fontSize: 11, marginLeft: 6 }}>
                {item.subunitDone}/{item.subunitTotal} · {subPct}%
              </span>
            )}
          </div>
        ) : (
          <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>
            Module complete — advance it in Curriculum.
          </div>
        )}
      </div>

      {lockedDone ? null : isCycleComplete ? (
        <Btn variant="primary" onClick={onImportPack}>
          Import next cycle
        </Btn>
      ) : isVocab ? (
        vocabDeck && vocabDeck.total > 0 ? (
          <Btn
            variant="primary"
            onClick={() =>
              onStartReview({
                deckId: vocabDeck.deckId,
                label: item.moduleName ?? item.trackName,
              })
            }
          >
            Start review
          </Btn>
        ) : (
          <Btn variant="subtle" onClick={onImportPack}>
            Import pack
          </Btn>
        )
      ) : item.generated ? (
        <Btn variant="primary" onClick={() => onStart(item)}>
          Log in Train
        </Btn>
      ) : item.nextUnitLabel ? (
        <div className="row" style={{ gap: 8 }}>
          {readable ? (
            <Btn variant="primary" onClick={() => onRead(item.resourceId!)}>
              Read
            </Btn>
          ) : hasResource ? (
            <Btn variant="subtle" onClick={() => onLinkFile(item.resourceId!)}>
              Link file
            </Btn>
          ) : null}
          {item.nextSubunitId ? (
            <Btn variant="subtle" onClick={() => onCheck(item.nextSubunitId!)}>
              Done
            </Btn>
          ) : (
            <Btn
              variant="subtle"
              onClick={() => onCompleteUnit(item.nextUnitId!, item.nextUnitLabel, hasResource)}
            >
              Done
            </Btn>
          )}
        </div>
      ) : null}
      </div>

      {item.generated && (
        <div className="list">
          {item.generated.steps.map((s, i) => (
            <div
              key={i}
              className="row spread"
              style={{ cursor: "default", padding: "3px 0", fontSize: 13 }}
            >
              <span className="grow truncate">{s.exerciseOrStep}</span>
              {/* Muted note left of the pill: pills + actions form a
                  right-aligned rail flush with the action button above. */}
              {s.note && <span className="muted" style={{ fontSize: 11 }}>{s.note}</span>}
              {s.target && <Pill tone="accent">{s.target}</Pill>}
              {/* Reading steps (grammar chapter / workbook exercises) get
                  their own Read + Done, mirroring prescribed-unit rows. */}
              {s.resourceId != null &&
                (isReadable(s.resourceFilePath) ? (
                  <Btn variant="subtle" onClick={() => onRead(s.resourceId!)}>
                    Read
                  </Btn>
                ) : (
                  <Btn variant="subtle" onClick={() => onLinkFile(s.resourceId!)}>
                    Link file
                  </Btn>
                ))}
              {s.subunitId != null && (
                <Btn variant="subtle" onClick={() => onCheck(s.subunitId!)}>
                  Done
                </Btn>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

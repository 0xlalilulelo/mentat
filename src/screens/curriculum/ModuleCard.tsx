import { useState } from "react";
import * as api from "../../api";
import type { MasteryAssessment, ModuleContext, ModuleNode } from "../../api/types";
import { MASTERY_TIERS, STATE_LABEL } from "../../api/types";
import { useAsync } from "../../lib/useAsync";
import { Btn, ErrorBanner } from "../../components/ui";
import { Menu } from "../../components/Menu";
import { moduleProgress, plural, startPrompt } from "../../lib/curriculumView";
import { BookRow, type BookHandlers } from "./BookRow";

const MODULE_STATUSES = ["planned", "active", "consolidating", "done"];

const STATUS_WORD: Record<string, string> = {
  planned: "Planned",
  active: "Active",
  consolidating: "Consolidating",
  done: "Finished",
};

type Tab = "books" | "notes" | "sessions" | "cards";

// How many notes, sessions or cards a tab lists before it stops.
const TAB_LIST_LIMIT = 30;

export interface ModuleHandlers extends BookHandlers {
  onSetModuleStatus: (moduleId: number, status: string) => void;
  onSetMastery: (moduleId: number, level: number) => void;
  onApplyComputed: (moduleId: number) => void;
}

interface ModuleCardProps extends ModuleHandlers {
  node: ModuleNode;
  assessment: MasteryAssessment | undefined;
}

/** One module: its mastery ladder, progress, and books, with notes, sessions
 *  and cards a tab away. */
export function ModuleCard({ node, assessment, ...handlers }: ModuleCardProps) {
  const m = node.module;
  const [tab, setTab] = useState<Tab>("books");
  const context = useAsync<ModuleContext>(() => api.moduleContext(m.id), [m.id]);
  const progress = moduleProgress(node);
  const prompt = startPrompt(node);
  const toAcquire = new Set(
    (context.data?.resources ?? []).filter((r) => r.acquireStatus === "to-acquire").map((r) => r.id),
  );
  const computedDiffers = assessment !== undefined && assessment.computedTier !== m.masteryLevel;

  const tabs: { id: Tab; label: string; count: number | null }[] = [
    { id: "books", label: "Books", count: node.units.length },
    { id: "notes", label: "Notes", count: context.data?.notes.length ?? null },
    { id: "sessions", label: "Sessions", count: context.data?.sessions.length ?? null },
    { id: "cards", label: "Cards", count: context.data?.cards.length ?? null },
  ];

  return (
    <section className="cv-module">
      <div className="cv-module-head">
        <div className="cv-module-title">
          <h3>{m.name}</h3>
          <span className={`cv-state ${m.status === "active" ? "live" : ""}`}>
            {STATUS_WORD[m.status] ?? m.status}
          </span>
          <Menu
            label={`More actions for ${m.name}`}
            items={MODULE_STATUSES.map((status) => ({
              label: `Mark ${(STATUS_WORD[status] ?? status).toLowerCase()}`,
              current: m.status === status,
              onSelect: () => handlers.onSetModuleStatus(m.id, status),
            }))}
          />
        </div>
        {m.outcome && <p className="cv-outcome">{m.outcome}</p>}

        <div className="cv-ladder" role="group" aria-label={`Mastery: ${MASTERY_TIERS[m.masteryLevel] ?? "Novice"}`}>
          {MASTERY_TIERS.map((name, level) => (
            <button
              type="button"
              key={name}
              className={`cv-step ${level === m.masteryLevel ? "on" : level < m.masteryLevel ? "past" : ""}`}
              aria-pressed={level === m.masteryLevel}
              title={`Set the level to ${name} by hand`}
              onClick={() => level !== m.masteryLevel && handlers.onSetMastery(m.id, level)}
            >
              {name}
            </button>
          ))}
        </div>
        {assessment && (
          <div className="cv-hint">
            <span title={assessment.rule || undefined}>{assessment.nextHint}</span>
            {computedDiffers && (
              <Btn variant="subtle" onClick={() => handlers.onApplyComputed(m.id)}>
                Your work so far earns {assessment.tierName}: set it
              </Btn>
            )}
          </div>
        )}

        <div className="cv-module-progress">
          <span className="cv-progress" aria-hidden="true">
            <i style={{ width: `${progress.percent}%` }} />
          </span>
          <span className="cv-num">
            {progress.done} / {plural(progress.total, "book")}
          </span>
        </div>
      </div>

      <div className="cv-tabs" role="tablist" aria-label={`${m.name} contents`}>
        {tabs.map((t) => (
          <button
            type="button"
            key={t.id}
            role="tab"
            aria-selected={tab === t.id}
            className={`cv-tab ${tab === t.id ? "on" : ""}`}
            onClick={() => setTab(t.id)}
          >
            {t.label}
            {t.count !== null && <span className="cv-num">{t.count}</span>}
          </button>
        ))}
      </div>

      {tab === "books" && (
        <>
          {prompt && (
            <div className="cv-start">
              <div>
                <p className="cv-start-title">
                  Start with <em>{prompt.title}</em>
                </p>
                <p className="cv-start-sub">Nothing here is started yet. This is the first book in the module.</p>
              </div>
              {prompt.unit.unit.resourceId !== null && (
                <Btn variant="primary" onClick={() => handlers.onRead(prompt.unit)}>
                  Read
                </Btn>
              )}
            </div>
          )}
          <div className="cv-books">
            {node.units.length === 0 && <p className="cv-tab-empty">No books in this module.</p>}
            {node.units.map((un) => (
              // The prompt above already carries this module's Read button.
              <BookRow
                key={un.unit.id}
                module={node}
                node={un}
                hideAction={prompt?.unit === un}
                toAcquire={un.unit.resourceId !== null && toAcquire.has(un.unit.resourceId)}
                {...handlers}
              />
            ))}
          </div>
        </>
      )}

      {tab !== "books" && (
        <div className="cv-tab-body" role="tabpanel" aria-label={tab}>
          {context.error && <ErrorBanner message={context.error} onRetry={context.reload} />}
          {context.data && <ContextList tab={tab} context={context.data} />}
        </div>
      )}
    </section>
  );
}

const TAB_EMPTY: Record<Exclude<Tab, "books">, string> = {
  notes: "No notes linked to this module yet.",
  sessions: "No sessions logged for this module yet.",
  cards: "No cards in this module yet.",
};

function ContextList({ tab, context }: { tab: Exclude<Tab, "books">; context: ModuleContext }) {
  const lines: { key: number; text: string; meta: string }[] =
    tab === "notes"
      ? context.notes.map((n) => ({ key: n.id, text: n.title ?? "Untitled", meta: n.noteType }))
      : tab === "sessions"
        ? context.sessions.map((s) => ({ key: s.id, text: s.note ?? "Session", meta: s.date.slice(0, 10) }))
        : context.cards.map((c) => ({
            key: c.id,
            text: c.front ?? "(card)",
            meta: STATE_LABEL[c.state] ?? String(c.state),
          }));

  if (lines.length === 0) return <p className="cv-tab-empty">{TAB_EMPTY[tab]}</p>;
  const shown = lines.slice(0, TAB_LIST_LIMIT);
  return (
    <>
      {shown.map((l) => (
        <div key={l.key} className="cv-line">
          <span className="cv-line-text">{l.text}</span>
          <span className="cv-line-meta">{l.meta}</span>
        </div>
      ))}
      {lines.length > shown.length && (
        <p className="cv-tab-empty">and {lines.length - shown.length} more</p>
      )}
    </>
  );
}

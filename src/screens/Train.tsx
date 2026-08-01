import { useEffect, useState } from "react";
import * as api from "../api";
import type { EntryInput } from "../api";
import type {
  ConsolidationItem,
  GeneratedSession,
  OverloadPlan,
  Session,
  SessionTemplate,
} from "../api/types";
import type { TrainFocus, View } from "../App";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Empty, Field, Panel, Pill, Spinner } from "../components/ui";
import { Guide, type GuideStep } from "../components/Guide";

// A generated session prefills the logger without needing a saved routine
// (PRD v1.2 §6.6 CR-5: generated sessions open the same logger).
interface Prefill {
  title: string;
  moduleId: number | null;
  templateId: number | null;
  // Training-cycle plan slot this session fulfils (Impl. Update v1.6):
  // logging stamps it so the cycle's next session advances.
  cycleSessionId?: number | null;
  rows: Row[];
}

const DOMAINS = ["study", "physical", "memory", "reading"];

// Generic explainer of the unified log model (no subject knowledge — PRD §11.1).
// Routines → live sessions → set/step entries, with previous-performance autofill
// and progressive overload / deload.
const TRAIN_GUIDE: GuideStep[] = [
  {
    title: "Start from Today or Consolidate",
    body: "Most sessions start on Today (it hands you a generated workout or study step). Train itself offers Consolidation over material you've already covered — decks with cards due to drill, and completed units to re-work. You author nothing.",
  },
  {
    title: "Log a live session",
    body: "Fill one row per exercise or step. Use the kg / reps / RPE fields for physical sets, or the free-text field for study steps (e.g. “12 problems · 8 pages”). Add as many rows as you need.",
  },
  {
    title: "Beat the previous numbers",
    body: "“Copy previous” pulls your last session forward. The Progressive Overload panel shows the bar to beat — a small load bump for numeric sets, or a deload back-off when the linked module is consolidating.",
  },
  {
    title: "Advanced — build a routine",
    body: "For a custom repeatable session, open Advanced to create a routine and pick its domain. Routines still log through this same logger; they're just no longer the default path.",
  },
];

interface Row {
  exercise: string;
  weight: string;
  reps: string;
  rpe: string;
  text: string;
}

const BLANK: Row = { exercise: "", weight: "", reps: "", rpe: "", text: "" };

function metricToRow(exercise: string, metricJson: string | null): Row {
  if (!metricJson) return { ...BLANK, exercise };
  try {
    const o = JSON.parse(metricJson) as Record<string, unknown>;
    if (typeof o.weight === "number" || typeof o.reps === "number") {
      return {
        exercise,
        weight: o.weight != null ? String(o.weight) : "",
        reps: o.reps != null ? String(o.reps) : "",
        rpe: o.rpe != null ? String(o.rpe) : "",
        text: "",
      };
    }
    if (typeof o.text === "string") return { ...BLANK, exercise, text: o.text };
  } catch {
    return { ...BLANK, exercise, text: metricJson };
  }
  return { ...BLANK, exercise };
}

// Turn a generated session's steps into editable logger rows: numeric steps
// (with metric_json) prefill kg/reps; instruction steps drop into the note field.
function generatedToRows(g: GeneratedSession): Row[] {
  const rows = g.steps.map((s) =>
    s.metricJson
      ? metricToRow(s.exerciseOrStep, s.metricJson)
      : { ...BLANK, exercise: s.exerciseOrStep, text: s.target ?? "" },
  );
  return rows.length > 0 ? rows : [{ ...BLANK }];
}

function rowToMetricJson(r: Row): string | undefined {
  const w = r.weight.trim();
  const reps = r.reps.trim();
  if (w !== "" && reps !== "") {
    const m: { weight: number; reps: number; rpe?: number } = {
      weight: Number(w),
      reps: Number(reps),
    };
    if (r.rpe.trim() !== "") m.rpe = Number(r.rpe);
    return JSON.stringify(m);
  }
  if (r.text.trim() !== "") return JSON.stringify({ text: r.text.trim() });
  return undefined;
}

export default function Train({
  focus,
  onNavigate,
}: {
  focus?: TrainFocus;
  onNavigate: (v: View) => void;
}) {
  const toast = useToast();
  const templates = useAsync<SessionTemplate[]>(() => api.listSessionTemplates(), []);
  const sessions = useAsync<Session[]>(() => api.listSessions(20), []);
  const consolidation = useAsync<ConsolidationItem[]>(() => api.consolidationMenu(), []);
  const [selected, setSelected] = useState<number | null>(null);
  const [consol, setConsol] = useState<Prefill | null>(null);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [newName, setNewName] = useState("");
  const [newDomain, setNewDomain] = useState("study");

  // Right-pane prefill: a session handed in from Today wins; else a consolidation
  // unit the user picked here. (A selected routine uses the template path below.)
  const prefill: Prefill | undefined = focus
    ? {
        title: focus.title,
        moduleId: focus.moduleId,
        templateId: focus.templateId,
        cycleSessionId: focus.generated.cycleSessionId,
        rows: generatedToRows(focus.generated),
      }
    : (consol ?? undefined);

  // Consolidate a completed Unit: open the logger with a single step to re-work,
  // logged against its module (no routine needed).
  const startUnit = (item: ConsolidationItem) => {
    setSelected(null);
    setConsol({
      title: `Consolidate · ${item.title}`,
      moduleId: item.moduleId,
      templateId: null,
      rows: [{ ...BLANK, exercise: item.title }],
    });
  };

  const pickTemplate = (id: number) => {
    setConsol(null);
    setSelected(id);
  };

  const createTemplate = async () => {
    if (!newName.trim()) return;
    try {
      const t = await api.createSessionTemplate({ name: newName.trim(), domain: newDomain });
      setNewName("");
      await templates.reload();
      pickTemplate(t.id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Train</h1>
          <div className="subtitle">One model for mind and body.</div>
        </div>
      </div>

      {templates.data && (
        <Guide
          title="How training works"
          intro="Train treats intellectual and physical work under one model: a routine is a reusable session definition; logging a session records what you actually did, with last time's numbers shown so you always know the bar to beat."
          steps={TRAIN_GUIDE}
          note="Numeric rows (weight × reps) drive the overload suggestion and the estimated-1RM chart; free-text steps get a “beat last time” nudge. A routine whose module is consolidating shows deload targets instead of pushes."
          defaultOpen={templates.data.length === 0}
          storageKey="guide.train"
        />
      )}

      <div className="tracklist-cols">
        <div>
          <Panel title={`Consolidate · ${consolidation.data?.length ?? 0}`}>
            {consolidation.loading && <Spinner />}
            {consolidation.data && consolidation.data.length === 0 && (
              <Empty>Nothing to consolidate yet — finish a unit or build up review cards.</Empty>
            )}
            <div className="list">
              {(consolidation.data ?? []).map((c) => (
                <div
                  key={`${c.kind}:${c.id}`}
                  className="list-item"
                  onClick={() => (c.kind === "deck" ? onNavigate("review") : startUnit(c))}
                >
                  <span className="dot" />
                  <div className="grow">
                    <div className="title truncate">{c.title}</div>
                    <div className="sub">
                      {c.kind === "deck" ? "drill" : "re-work"}
                      {c.context ? ` · ${c.context}` : ""}
                    </div>
                  </div>
                </div>
              ))}
            </div>
          </Panel>

          <Panel title="Recent sessions">
            {sessions.loading && <Spinner />}
            {sessions.data && sessions.data.length === 0 && <Empty>No sessions logged.</Empty>}
            <div className="list">
              {(sessions.data ?? []).map((s) => (
                <div key={s.id} className="list-item" style={{ cursor: "default" }}>
                  <div className="grow">
                    <div className="title">{s.date.slice(0, 10)}</div>
                    <div className="sub truncate">{s.note ?? ""}</div>
                  </div>
                  {s.durationMin != null && <span className="muted">{s.durationMin}m</span>}
                  {s.selfRating != null && <span className="muted">★{s.selfRating}</span>}
                </div>
              ))}
            </div>
          </Panel>

          <Panel
            title="Advanced · routines"
            action={
              <Btn variant="ghost" onClick={() => setShowAdvanced((v) => !v)}>
                {showAdvanced ? "Hide" : "Show"}
              </Btn>
            }
          >
            {showAdvanced ? (
              <>
                {templates.loading && <Spinner />}
                {templates.data && templates.data.length === 0 && <Empty>No routines yet.</Empty>}
                <div className="list">
                  {(templates.data ?? []).map((t) => (
                    <div
                      key={t.id}
                      className={`list-item ${selected === t.id ? "selected" : ""}`}
                      onClick={() => pickTemplate(t.id)}
                    >
                      <span className="dot" />
                      <div className="grow">
                        <div className="title">{t.name}</div>
                        <div className="sub">{t.domain}</div>
                      </div>
                    </div>
                  ))}
                </div>
                <div className="row" style={{ marginTop: 14 }}>
                  <input
                    type="text"
                    placeholder="New routine name"
                    value={newName}
                    onChange={(e) => setNewName(e.target.value)}
                  />
                  <select value={newDomain} onChange={(e) => setNewDomain(e.target.value)} style={{ width: 120 }}>
                    {DOMAINS.map((d) => (
                      <option key={d} value={d}>{d}</option>
                    ))}
                  </select>
                  <Btn variant="primary" onClick={() => void createTemplate()}>Add</Btn>
                </div>
              </>
            ) : (
              <div className="muted" style={{ fontSize: 13 }}>
                Custom repeatable sessions. They log through this same logger — routines are no
                longer the default path.
              </div>
            )}
          </Panel>
        </div>

        {prefill ? (
          <Logger
            key={`gen:${prefill.title}`}
            template={null}
            prefill={prefill}
            onLogged={() => {
              void sessions.reload();
              void consolidation.reload();
            }}
          />
        ) : selected !== null ? (
          <Logger
            key={`tpl:${selected}`}
            template={(templates.data ?? []).find((t) => t.id === selected) ?? null}
            onLogged={() => {
              void sessions.reload();
              void consolidation.reload();
            }}
          />
        ) : (
          <Panel>
            <Empty>Pick something to consolidate — or start a session from Today.</Empty>
          </Panel>
        )}
      </div>
    </>
  );
}

function Logger({
  template,
  prefill,
  onLogged,
}: {
  template: SessionTemplate | null;
  prefill?: Prefill;
  onLogged: () => void;
}) {
  const toast = useToast();
  const [rows, setRows] = useState<Row[]>(prefill?.rows ?? [{ ...BLANK }]);
  const [duration, setDuration] = useState("");
  const [rating, setRating] = useState("3");
  const [note, setNote] = useState("");
  const [overload, setOverload] = useState<OverloadPlan | null>(null);
  const [busy, setBusy] = useState(false);

  // What this session logs against — a routine and/or a curriculum module.
  const templateId = template?.id ?? prefill?.templateId ?? null;
  const moduleId = template?.moduleId ?? prefill?.moduleId ?? null;
  const title = prefill?.title ?? (template ? `Log · ${template.name}` : "Log");

  const loadOverload = (id: number) => {
    api
      .overloadSuggestion(id)
      .then(setOverload)
      .catch(() => setOverload(null));
  };

  // Template path resets the form and loads the bar-to-beat. The prefill path is
  // seeded once via useState (remounted by a `key`), so leave its rows intact.
  useEffect(() => {
    if (!template) return;
    setRows([{ ...BLANK }]);
    setNote("");
    loadOverload(template.id);
  }, [template]);

  if (!template && !prefill) return null;

  const setRow = (i: number, patch: Partial<Row>) =>
    setRows((rs) => rs.map((r, idx) => (idx === i ? { ...r, ...patch } : r)));
  const addRow = () => setRows((rs) => [...rs, { ...BLANK }]);
  const removeRow = (i: number) => setRows((rs) => rs.filter((_, idx) => idx !== i));

  const copyPrevious = async () => {
    if (templateId == null) return;
    try {
      const prev = await api.previousPerformance(templateId);
      if (prev && prev.entries.length > 0) {
        setRows(prev.entries.map((e) => metricToRow(e.exerciseOrStep, e.metricJson)));
      } else {
        toast("No previous session to copy");
      }
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const save = async () => {
    const entries: EntryInput[] = rows
      .filter((r) => r.exercise.trim() !== "")
      .map((r) => ({ exerciseOrStep: r.exercise.trim(), metricJson: rowToMetricJson(r) }));
    setBusy(true);
    try {
      await api.logSession({
        templateId,
        moduleId,
        cycleSessionId: prefill?.cycleSessionId ?? undefined,
        durationMin: duration ? Number(duration) : undefined,
        selfRating: Number(rating),
        note: note.trim() || undefined,
        entries,
      });
      toast("Session logged");
      setRows([{ ...BLANK }]);
      setDuration("");
      setNote("");
      onLogged();
      if (template) loadOverload(template.id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title={title}
      action={
        <div className="row">
          {overload?.deload && <Pill tone="consolidating">deload week</Pill>}
          {templateId != null && (
            <Btn variant="ghost" onClick={() => void copyPrevious()}>Copy previous</Btn>
          )}
        </div>
      }
    >
      {overload?.deload && (
        <div className="catchup-banner" style={{ marginBottom: 14 }}>
          <span>
            ◷ This module is consolidating — back off ~10% and prioritize quality over new PRs.
          </span>
        </div>
      )}

      {overload && overload.suggestions.length > 0 && (
        <div style={{ marginBottom: 14 }}>
          <div className="muted" style={{ fontSize: 12, marginBottom: 4 }}>
            PROGRESSIVE OVERLOAD — {overload.deload ? "deload targets" : "the bar to beat"}
          </div>
          <div className="list">
            {overload.suggestions.map((s, i) => (
              <div key={i} className="list-item" style={{ cursor: "default", padding: "6px 4px" }}>
                <span className="grow truncate">{s.exercise}</span>
                <span className="mono dim" style={{ marginRight: 10 }}>{s.previous || "—"}</span>
                <Pill tone="accent">{s.suggestion}</Pill>
              </div>
            ))}
          </div>
        </div>
      )}

      <div className="col">
        <div className="row set-head muted">
          <span className="grow">Exercise / step</span>
          <span className="set-num">kg</span>
          <span className="set-num">reps</span>
          <span className="set-num">RPE</span>
          <span className="grow">or note</span>
          <span style={{ width: 36 }} />
        </div>
        {rows.map((r, i) => (
          <div className="row" key={i}>
            <input
              className="grow"
              type="text"
              placeholder="Exercise / step"
              value={r.exercise}
              onChange={(e) => setRow(i, { exercise: e.target.value })}
            />
            <input
              className="set-num"
              type="number"
              placeholder="kg"
              value={r.weight}
              onChange={(e) => setRow(i, { weight: e.target.value })}
            />
            <input
              className="set-num"
              type="number"
              placeholder="reps"
              value={r.reps}
              onChange={(e) => setRow(i, { reps: e.target.value })}
            />
            <input
              className="set-num"
              type="number"
              placeholder="RPE"
              value={r.rpe}
              onChange={(e) => setRow(i, { rpe: e.target.value })}
            />
            <input
              className="grow"
              type="text"
              placeholder="e.g. 12 problems · 8 pages"
              value={r.text}
              onChange={(e) => setRow(i, { text: e.target.value })}
            />
            <Btn variant="ghost" onClick={() => removeRow(i)}>✕</Btn>
          </div>
        ))}
        <Btn variant="subtle" onClick={addRow} style={{ alignSelf: "flex-start" }}>+ Row</Btn>
      </div>

      <div className="grid grid-3" style={{ marginTop: 16 }}>
        <Field label="Duration (min)">
          <input type="number" value={duration} onChange={(e) => setDuration(e.target.value)} />
        </Field>
        <Field label="Self-rating (1–5)">
          <select value={rating} onChange={(e) => setRating(e.target.value)}>
            {[1, 2, 3, 4, 5].map((n) => (
              <option key={n} value={n}>{n}</option>
            ))}
          </select>
        </Field>
        <div />
      </div>
      <Field label="Note">
        <textarea value={note} onChange={(e) => setNote(e.target.value)} rows={3} style={{ fontFamily: "var(--font)" }} />
      </Field>

      <Btn variant="primary" disabled={busy} onClick={() => void save()}>Save session</Btn>
    </Panel>
  );
}

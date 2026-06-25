import { useEffect, useState } from "react";
import * as api from "../api";
import type { EntryInput } from "../api";
import type { Session, SessionTemplate } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Empty, Field, Panel, Spinner } from "../components/ui";

const DOMAINS = ["study", "physical", "memory", "reading"];

interface Row {
  exercise: string;
  metric: string;
}

function metricToText(metricJson: string | null): string {
  if (!metricJson) return "";
  try {
    const o = JSON.parse(metricJson) as Record<string, unknown>;
    if (typeof o.text === "string") return o.text;
    return Object.entries(o)
      .map(([k, v]) => `${k}:${v}`)
      .join(" ");
  } catch {
    return metricJson;
  }
}

export default function Train() {
  const toast = useToast();
  const templates = useAsync<SessionTemplate[]>(() => api.listSessionTemplates(), []);
  const sessions = useAsync<Session[]>(() => api.listSessions(20), []);
  const [selected, setSelected] = useState<number | null>(null);
  const [newName, setNewName] = useState("");
  const [newDomain, setNewDomain] = useState("study");

  const createTemplate = async () => {
    if (!newName.trim()) return;
    try {
      const t = await api.createSessionTemplate({ name: newName.trim(), domain: newDomain });
      setNewName("");
      await templates.reload();
      setSelected(t.id);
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

      <div className="tracklist-cols">
        <div>
          <Panel title="Routines">
            {templates.loading && <Spinner />}
            {templates.data && templates.data.length === 0 && <Empty>No routines yet.</Empty>}
            <div className="list">
              {(templates.data ?? []).map((t) => (
                <div
                  key={t.id}
                  className={`list-item ${selected === t.id ? "selected" : ""}`}
                  onClick={() => setSelected(t.id)}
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
              <select value={newDomain} onChange={(e) => setNewDomain(e.target.value)} style={{ width: 130 }}>
                {DOMAINS.map((d) => (
                  <option key={d} value={d}>
                    {d}
                  </option>
                ))}
              </select>
              <Btn variant="primary" onClick={() => void createTemplate()}>
                Add
              </Btn>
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
        </div>

        {selected !== null ? (
          <Logger
            template={(templates.data ?? []).find((t) => t.id === selected) ?? null}
            onLogged={() => void sessions.reload()}
          />
        ) : (
          <Panel>
            <Empty>Select a routine to log a session.</Empty>
          </Panel>
        )}
      </div>
    </>
  );
}

function Logger({
  template,
  onLogged,
}: {
  template: SessionTemplate | null;
  onLogged: () => void;
}) {
  const toast = useToast();
  const [rows, setRows] = useState<Row[]>([{ exercise: "", metric: "" }]);
  const [duration, setDuration] = useState("");
  const [rating, setRating] = useState("3");
  const [note, setNote] = useState("");
  const [prev, setPrev] = useState<Row[] | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!template) return;
    setRows([{ exercise: "", metric: "" }]);
    setNote("");
    api
      .previousPerformance(template.id)
      .then((p) => {
        if (p) setPrev(p.entries.map((e) => ({ exercise: e.exerciseOrStep, metric: metricToText(e.metricJson) })));
        else setPrev(null);
      })
      .catch(() => setPrev(null));
  }, [template]);

  if (!template) return null;

  const setRow = (i: number, patch: Partial<Row>) =>
    setRows((rs) => rs.map((r, idx) => (idx === i ? { ...r, ...patch } : r)));
  const addRow = () => setRows((rs) => [...rs, { exercise: "", metric: "" }]);
  const removeRow = (i: number) => setRows((rs) => rs.filter((_, idx) => idx !== i));
  const usePrev = () => prev && prev.length > 0 && setRows(prev.map((r) => ({ ...r })));

  const save = async () => {
    const entries: EntryInput[] = rows
      .filter((r) => r.exercise.trim() !== "")
      .map((r) => ({
        exerciseOrStep: r.exercise.trim(),
        metricJson: r.metric.trim() ? JSON.stringify({ text: r.metric.trim() }) : undefined,
      }));
    setBusy(true);
    try {
      await api.logSession({
        templateId: template.id,
        moduleId: template.moduleId,
        durationMin: duration ? Number(duration) : undefined,
        selfRating: Number(rating),
        note: note.trim() || undefined,
        entries,
      });
      toast("Session logged");
      setRows([{ exercise: "", metric: "" }]);
      setDuration("");
      setNote("");
      onLogged();
      const p = await api.previousPerformance(template.id);
      setPrev(p ? p.entries.map((e) => ({ exercise: e.exerciseOrStep, metric: metricToText(e.metricJson) })) : null);
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title={`Log · ${template.name}`}
      action={
        prev && prev.length > 0 ? (
          <Btn variant="ghost" onClick={usePrev}>
            Copy previous
          </Btn>
        ) : undefined
      }
    >
      {prev && prev.length > 0 && (
        <div style={{ marginBottom: 14 }}>
          <div className="muted" style={{ fontSize: 12, marginBottom: 4 }}>
            PREVIOUS PERFORMANCE — the bar to beat
          </div>
          <div className="list">
            {prev.map((r, i) => (
              <div key={i} className="list-item" style={{ cursor: "default", padding: "6px 4px" }}>
                <span className="grow truncate">{r.exercise}</span>
                <span className="mono dim">{r.metric}</span>
              </div>
            ))}
          </div>
        </div>
      )}

      <div className="col">
        {rows.map((r, i) => (
          <div className="row" key={i}>
            <input
              type="text"
              placeholder="Exercise / step"
              value={r.exercise}
              onChange={(e) => setRow(i, { exercise: e.target.value })}
            />
            <input
              type="text"
              placeholder="e.g. 100×5 @8  ·  12 problems"
              value={r.metric}
              onChange={(e) => setRow(i, { metric: e.target.value })}
            />
            <Btn variant="ghost" onClick={() => removeRow(i)}>
              ✕
            </Btn>
          </div>
        ))}
        <Btn variant="subtle" onClick={addRow} style={{ alignSelf: "flex-start" }}>
          + Row
        </Btn>
      </div>

      <div className="grid grid-3" style={{ marginTop: 16 }}>
        <Field label="Duration (min)">
          <input type="number" value={duration} onChange={(e) => setDuration(e.target.value)} />
        </Field>
        <Field label="Self-rating (1–5)">
          <select value={rating} onChange={(e) => setRating(e.target.value)}>
            {[1, 2, 3, 4, 5].map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </Field>
        <div />
      </div>
      <Field label="Note">
        <textarea value={note} onChange={(e) => setNote(e.target.value)} rows={3} style={{ fontFamily: "var(--font)" }} />
      </Field>

      <Btn variant="primary" disabled={busy} onClick={() => void save()}>
        Save session
      </Btn>
    </Panel>
  );
}

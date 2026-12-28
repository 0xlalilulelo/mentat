import { useEffect, useMemo, useState } from "react";
import * as api from "../api";
import type {
  Graph,
  MasteryAssessment,
  ModuleBrief,
  ModuleContext,
  Phase,
  Track,
  TrackTree,
  UnitNode,
} from "../api/types";
import { MASTERY_TIERS, STATE_LABEL } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { GraphView } from "../components/GraphView";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner } from "../components/ui";
import { confirmAction } from "../lib/confirm";

const STATUSES = ["planned", "active", "consolidating", "done"];
// Units have no "consolidating" tier (that's a module concept).
const UNIT_STATUSES = ["planned", "active", "done"];

function statusTone(status: string): string | undefined {
  if (status === "active") return "active";
  if (status === "done") return "done";
  if (status === "consolidating") return "consolidating";
  return undefined;
}

function tierTone(tier: number): string | undefined {
  if (tier >= 3) return "done";
  if (tier >= 1) return "active";
  return undefined;
}

export default function Curriculum() {
  const [tab, setTab] = useState<"map" | "graph" | "phases">("map");
  return (
    <>
      <div className="content-head">
        <div>
          <h1>Curriculum</h1>
          <div className="subtitle">The whole program, expressed as data.</div>
        </div>
        <div className="row">
          <Btn variant={tab === "map" ? "primary" : "ghost"} onClick={() => setTab("map")}>
            Map
          </Btn>
          <Btn variant={tab === "graph" ? "primary" : "ghost"} onClick={() => setTab("graph")}>
            Graph
          </Btn>
          <Btn variant={tab === "phases" ? "primary" : "ghost"} onClick={() => setTab("phases")}>
            Phases
          </Btn>
        </div>
      </div>
      {tab === "map" && <MapView />}
      {tab === "graph" && <DependencyGraph />}
      {tab === "phases" && <PhasesView />}
    </>
  );
}

// ---- Dependency graph (PRD §6.2 [P3] — prereq DAG zoom-out) ----------------

function DependencyGraph() {
  const tracks = useAsync(() => api.listTracks(), []);
  const [trackId, setTrackId] = useState<number | "all">("all");
  const graph = useAsync<Graph>(
    () => api.moduleGraph(trackId === "all" ? null : trackId),
    [trackId],
  );

  return (
    <Panel
      title="Module dependency graph"
      action={
        <select
          value={trackId}
          onChange={(e) => setTrackId(e.target.value === "all" ? "all" : Number(e.target.value))}
          style={{ width: 200 }}
        >
          <option value="all">All tracks</option>
          {(tracks.data ?? []).map((t: Track) => (
            <option key={t.id} value={t.id}>
              {t.name}
            </option>
          ))}
        </select>
      }
    >
      <div className="muted" style={{ fontSize: 12, marginBottom: 10 }}>
        Columns are prerequisite depth — a module sits to the right of everything it depends on.
        Colour shows status: <span style={{ color: "var(--good)" }}>active</span>,{" "}
        <span style={{ color: "var(--warn)" }}>consolidating</span>,{" "}
        <span style={{ color: "var(--accent)" }}>done</span>.
      </div>
      {graph.loading && <Spinner />}
      {graph.error && <ErrorBanner message={graph.error} onRetry={graph.reload} />}
      {graph.data && <GraphView graph={graph.data} layout="dag" />}
    </Panel>
  );
}

// ---- Map view -------------------------------------------------------------

function MapView() {
  const toast = useToast();
  const tracks = useAsync(() => api.listTracks(), []);
  const [selected, setSelected] = useState<number | null>(null);

  useEffect(() => {
    if (selected === null && tracks.data && tracks.data.length > 0) {
      setSelected(tracks.data[0].id);
    }
  }, [tracks.data, selected]);

  return (
    <>
      {tracks.loading && <Spinner label="Loading tracks…" />}
      {tracks.error && <ErrorBanner message={tracks.error} onRetry={tracks.reload} />}
      {tracks.data && (
        <div className="tracklist-cols">
          <Panel title={`Tracks · ${tracks.data.length}`}>
            <div className="list">
              {tracks.data.map((t: Track) => (
                <div
                  key={t.id}
                  className={`list-item ${selected === t.id ? "selected" : ""}`}
                  style={t.archived ? { opacity: 0.55 } : undefined}
                  onClick={() => setSelected(t.id)}
                >
                  <div className="grow">
                    <div className="title">
                      {t.name}
                      {t.archived && (
                        <span className="muted" style={{ fontSize: 11, marginLeft: 8 }}>
                          archived
                        </span>
                      )}
                    </div>
                    {t.goal && <div className="sub truncate">{t.goal}</div>}
                  </div>
                  {/* Archive hides a track everywhere (Today, rotation,
                      dashboards) without touching its data — reversible. */}
                  <Btn
                    variant="ghost"
                    onClick={async (e) => {
                      e.stopPropagation();
                      if (
                        !t.archived &&
                        !(await confirmAction(
                          `Archive "${t.name}"? It disappears from Today and the ` +
                            "rotation; all its data is kept and this is reversible.",
                        ))
                      )
                        return;
                      try {
                        await api.archiveTrack(t.id, !t.archived);
                        void tracks.reload();
                      } catch (err) {
                        toast(getErrorMessage(err), true);
                      }
                    }}
                  >
                    {t.archived ? "Unarchive" : "Archive"}
                  </Btn>
                </div>
              ))}
            </div>
          </Panel>
          {selected !== null ? (
            <TrackDetail trackId={selected} />
          ) : (
            <Panel>
              <Empty>Select a track.</Empty>
            </Panel>
          )}
        </div>
      )}
    </>
  );
}

function TrackDetail({ trackId }: { trackId: number }) {
  const toast = useToast();
  const tree = useAsync<TrackTree>(() => api.getTrackTree(trackId), [trackId]);
  const mastery = useAsync<MasteryAssessment[]>(() => api.trackMastery(trackId), [trackId]);
  const [openContext, setOpenContext] = useState<number | null>(null);

  const byModule = useMemo(() => {
    const m = new Map<number, MasteryAssessment>();
    for (const a of mastery.data ?? []) m.set(a.moduleId, a);
    return m;
  }, [mastery.data]);

  const reloadAll = () => {
    void tree.reload();
    void mastery.reload();
  };

  const setModuleStatus = async (id: number, status: string) => {
    try {
      await api.updateModule(id, { status });
      reloadAll();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const setMastery = async (id: number, level: number) => {
    try {
      await api.updateModule(id, { masteryLevel: level });
      reloadAll();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const applyComputed = async (id: number) => {
    try {
      await api.applyComputedMastery(id);
      toast("Mastery set to the computed tier");
      reloadAll();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  // Status changes are explicit (a select), not a whole-row click — so browsing
  // the curriculum can't accidentally advance or complete a unit.
  const setUnitStatus = async (id: number, status: string) => {
    try {
      await api.updateUnit(id, { status });
      reloadAll();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  // Check a sub-unit off (Impl. Update v1.4). The cascade updates the parent
  // unit's status and may complete the module, so reload mastery too.
  const toggleSubunit = async (id: number, done: boolean) => {
    try {
      await api.setSubunitStatus(id, done ? "done" : "planned");
      reloadAll();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  if (tree.loading) return <Panel><Spinner /></Panel>;
  if (tree.error) return <Panel><ErrorBanner message={tree.error} onRetry={tree.reload} /></Panel>;
  if (!tree.data) return <Panel><Empty>Not found.</Empty></Panel>;

  return (
    <Panel
      title={tree.data.track.name}
      action={<span className="muted">{tree.data.modules.length} modules</span>}
    >
      {tree.data.track.goal && <p className="dim" style={{ marginTop: 0 }}>{tree.data.track.goal}</p>}
      {tree.data.modules.length === 0 && <Empty>No modules yet.</Empty>}

      {tree.data.modules.map((node) => {
        const a = byModule.get(node.module.id);
        return (
          <div className="tree-module" key={node.module.id}>
            <div className="tree-module-head">
              <div className="grow">
                <div style={{ fontWeight: 600 }}>{node.module.name}</div>
                {node.module.outcome && <div className="sub muted">{node.module.outcome}</div>}
              </div>
              {a && <Pill tone={tierTone(a.computedTier)}>{a.tierName}</Pill>}
              <Pill tone={statusTone(node.module.status)}>{node.module.status}</Pill>
              <select
                value={node.module.status}
                onChange={(e) => void setModuleStatus(node.module.id, e.target.value)}
                style={{ width: 130 }}
              >
                {STATUSES.map((s) => (
                  <option key={s} value={s}>{s}</option>
                ))}
              </select>
            </div>

            <div className="tree-units">
              {/* Computed mastery (PRD §6.2.1) */}
              {a && (
                <div className="mastery-box">
                  <div className="row spread">
                    <div className="grow">
                      <div className="sub" style={{ fontWeight: 500 }}>{a.rule}</div>
                      <div className="muted" style={{ fontSize: 11 }}>{a.nextHint}</div>
                    </div>
                    {a.computedTier !== node.module.masteryLevel && (
                      <Btn variant="subtle" onClick={() => void applyComputed(node.module.id)}>
                        Set → {a.tierName}
                      </Btn>
                    )}
                  </div>
                </div>
              )}

              {/* Manual override */}
              <div className="row spread" style={{ margin: "8px 0" }}>
                <div
                  className="mastery-track"
                  title={`Stored tier: ${MASTERY_TIERS[node.module.masteryLevel] ?? "Novice"}`}
                >
                  {[1, 2, 3, 4, 5].map((i) => (
                    <button
                      key={i}
                      className={`mastery-seg ${node.module.masteryLevel >= i ? "on" : ""}`}
                      onClick={() => void setMastery(node.module.id, i)}
                      title={MASTERY_TIERS[i]}
                    />
                  ))}
                </div>
                <span className="muted" style={{ fontSize: 11 }}>
                  override · {MASTERY_TIERS[node.module.masteryLevel] ?? "Novice"}
                </span>
              </div>

              {node.units.map((un) => (
                <UnitRow
                  key={un.unit.id}
                  node={un}
                  onSetStatus={setUnitStatus}
                  onToggleSubunit={toggleSubunit}
                />
              ))}
              {node.units.length === 0 && <div className="muted" style={{ fontSize: 12 }}>No units.</div>}

              <button
                className="context-toggle"
                onClick={() => setOpenContext(openContext === node.module.id ? null : node.module.id)}
              >
                {openContext === node.module.id ? "▾ Hide context" : "▸ Resources · Notes · Sessions · Cards"}
              </button>
              {openContext === node.module.id && <ModuleContextView moduleId={node.module.id} />}
            </div>
          </div>
        );
      })}
    </Panel>
  );
}

// One unit row. Whole-work units keep the explicit status select; sub-unitised
// works (Impl. Update v1.4) show chapter-level progress and a checkbox per
// division — checking one advances completion via the cascade.
function UnitRow({
  node,
  onSetStatus,
  onToggleSubunit,
}: {
  node: UnitNode;
  onSetStatus: (id: number, status: string) => void;
  onToggleSubunit: (id: number, done: boolean) => void;
}) {
  const u = node.unit;
  const subs = node.subunits;
  const hasSub = subs.length > 0;
  const done = subs.filter((s) => s.status === "done").length;
  const pct = hasSub ? Math.round((done / subs.length) * 100) : 0;

  return (
    <div>
      <div className="tree-unit">
        <span className={`dot ${u.status === "done" ? "done" : u.status === "active" ? "active" : ""}`} />
        <span className="grow truncate">{u.name}</span>
        {hasSub ? (
          <span className="muted" style={{ fontSize: 11, whiteSpace: "nowrap" }}>
            {done}/{subs.length} · {pct}%
          </span>
        ) : (
          <select
            value={u.status}
            onChange={(e) => onSetStatus(u.id, e.target.value)}
            style={{ width: 110 }}
            aria-label={`Status for ${u.name}`}
          >
            {UNIT_STATUSES.map((s) => (
              <option key={s} value={s}>{s}</option>
            ))}
          </select>
        )}
      </div>
      {hasSub && (
        <div style={{ margin: "2px 0 8px 26px", display: "flex", flexDirection: "column", gap: 3 }}>
          {subs.map((s) => (
            <label
              key={s.id}
              style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12, cursor: "pointer" }}
            >
              <input
                type="checkbox"
                checked={s.status === "done"}
                onChange={(e) => onToggleSubunit(s.id, e.target.checked)}
              />
              <span
                style={{
                  textDecoration: s.status === "done" ? "line-through" : "none",
                  opacity: s.status === "done" ? 0.55 : 1,
                }}
              >
                {s.name}
              </span>
            </label>
          ))}
        </div>
      )}
    </div>
  );
}

function ModuleContextView({ moduleId }: { moduleId: number }) {
  const { data, error, loading, reload } = useAsync<ModuleContext>(
    () => api.moduleContext(moduleId),
    [moduleId],
  );
  if (loading) return <Spinner />;
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return null;

  const section = (label: string, items: string[]) => (
    <div className="context-col">
      <div className="muted" style={{ fontSize: 11, marginBottom: 4 }}>
        {label} · {items.length}
      </div>
      {items.length === 0 ? (
        <div className="muted" style={{ fontSize: 12 }}>—</div>
      ) : (
        items.slice(0, 8).map((s, i) => (
          <div key={i} className="sub truncate">{s}</div>
        ))
      )}
    </div>
  );

  return (
    <div className="context-grid">
      {section("RESOURCES", data.resources.map((r) => `${r.title} (${r.acquireStatus})`))}
      {section("NOTES", data.notes.map((n) => n.title ?? "Untitled"))}
      {section("SESSIONS", data.sessions.map((s) => `${s.date.slice(0, 10)}${s.note ? ` · ${s.note}` : ""}`))}
      {section("CARDS", data.cards.map((c) => `${c.front ?? "(card)"} [${STATE_LABEL[c.state] ?? c.state}]`))}
    </div>
  );
}

// ---- Phases view ----------------------------------------------------------

function PhasesView() {
  const toast = useToast();
  const phases = useAsync<Phase[]>(() => api.listPhases(), []);
  const modules = useAsync<ModuleBrief[]>(() => api.listModules(), []);
  const [newName, setNewName] = useState("");

  const create = async () => {
    if (!newName.trim()) return;
    try {
      await api.createPhase({ name: newName.trim() });
      setNewName("");
      await phases.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const move = async (index: number, dir: -1 | 1) => {
    const list = phases.data ?? [];
    const j = index + dir;
    if (j < 0 || j >= list.length) return;
    const ids = list.map((p) => p.id);
    [ids[index], ids[j]] = [ids[j], ids[index]];
    try {
      await api.reorderPhases(ids);
      await phases.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title="Phases — multi-year sequencing"
      action={
        <div className="row">
          <input
            type="text"
            placeholder="New phase name"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            style={{ width: 220 }}
          />
          <Btn variant="primary" onClick={() => void create()}>
            Add
          </Btn>
        </div>
      }
    >
      {phases.loading && <Spinner />}
      {phases.error && <ErrorBanner message={phases.error} onRetry={phases.reload} />}
      {phases.data && phases.data.length === 0 && <Empty>No phases yet. Add one to schedule modules.</Empty>}
      {phases.data?.map((p, i) => (
        <PhaseRow
          key={p.id}
          phase={p}
          modules={modules.data ?? []}
          first={i === 0}
          last={i === (phases.data?.length ?? 0) - 1}
          onMove={(dir) => void move(i, dir)}
          onChanged={() => void phases.reload()}
        />
      ))}
    </Panel>
  );
}

function PhaseRow({
  phase,
  modules,
  first,
  last,
  onMove,
  onChanged,
}: {
  phase: Phase;
  modules: ModuleBrief[];
  first: boolean;
  last: boolean;
  onMove: (dir: -1 | 1) => void;
  onChanged: () => void;
}) {
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(phase.name);
  const [start, setStart] = useState(phase.startDate ?? "");
  const [end, setEnd] = useState(phase.endDate ?? "");
  const member = useMemo(() => new Set(phase.moduleIds), [phase.moduleIds]);

  const saveMeta = async () => {
    try {
      await api.updatePhase(phase.id, {
        name: name.trim() || phase.name,
        startDate: start || null,
        endDate: end || null,
      });
      toast("Phase saved");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const toggleModule = async (moduleId: number) => {
    const next = new Set(member);
    if (next.has(moduleId)) next.delete(moduleId);
    else next.add(moduleId);
    try {
      await api.setPhaseModules(phase.id, [...next]);
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const remove = async () => {
    if (!(await confirmAction(`Delete phase "${phase.name}"?`))) return;
    try {
      await api.deletePhase(phase.id);
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  // group modules by track for the membership picker
  const byTrack = useMemo(() => {
    const groups = new Map<string, ModuleBrief[]>();
    for (const m of modules) {
      const arr = groups.get(m.trackName) ?? [];
      arr.push(m);
      groups.set(m.trackName, arr);
    }
    return [...groups.entries()];
  }, [modules]);

  return (
    <div className="tree-module">
      <div className="tree-module-head">
        <div className="grow">
          <div style={{ fontWeight: 600 }}>{phase.name}</div>
          <div className="sub muted">{phase.moduleIds.length} modules scheduled</div>
        </div>
        <Btn variant="ghost" disabled={first} onClick={() => onMove(-1)}>↑</Btn>
        <Btn variant="ghost" disabled={last} onClick={() => onMove(1)}>↓</Btn>
        <Btn variant="ghost" onClick={() => setOpen(!open)}>{open ? "Close" : "Edit"}</Btn>
      </div>
      {open && (
        <div className="tree-units">
          <div className="grid grid-3">
            <Field label="Name">
              <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
            </Field>
            <Field label="Start (YYYY-MM-DD)">
              <input type="text" value={start} onChange={(e) => setStart(e.target.value)} placeholder="optional" />
            </Field>
            <Field label="End (YYYY-MM-DD)">
              <input type="text" value={end} onChange={(e) => setEnd(e.target.value)} placeholder="optional" />
            </Field>
          </div>
          <div className="row" style={{ marginBottom: 12 }}>
            <Btn variant="primary" onClick={() => void saveMeta()}>Save</Btn>
            <Btn variant="danger" onClick={() => void remove()}>Delete phase</Btn>
          </div>

          <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>SCHEDULED MODULES</div>
          {byTrack.map(([trackName, mods]) => (
            <div key={trackName} style={{ marginBottom: 8 }}>
              <div className="sub" style={{ fontWeight: 600, marginBottom: 4 }}>{trackName}</div>
              <div className="row row-wrap">
                {mods.map((m) => (
                  <button
                    key={m.id}
                    className={`chip ${member.has(m.id) ? "chip-on" : ""}`}
                    onClick={() => void toggleModule(m.id)}
                  >
                    {m.name}
                  </button>
                ))}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

import { useMemo, useState } from "react";
import * as api from "../api";
import type { Graph, ModuleBrief, Phase, Resource, Track } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { GraphView } from "../components/GraphView";
import { Btn, Empty, ErrorBanner, Field, Panel, Spinner } from "../components/ui";
import { confirmAction } from "../lib/confirm";
import { MapView } from "./curriculum/MapView";
import "../styles/curriculum.css";

interface CurriculumProps {
  onOpenReader: (resource: Resource) => void;
}

export default function Curriculum({ onOpenReader }: CurriculumProps) {
  const [tab, setTab] = useState<"map" | "graph" | "phases">("map");
  return (
    <>
      <div className="content-head">
        <div>
          <h1>Curriculum</h1>
          <div className="subtitle">Your reading plan: every track, what you have finished, and what comes next.</div>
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
      {tab === "map" && <MapView onOpenReader={onOpenReader} />}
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

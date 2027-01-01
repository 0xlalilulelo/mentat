import { useEffect, useMemo, useState } from "react";
import * as api from "../../api";
import type { MasteryAssessment, Resource, TrackTree, UnitNode } from "../../api/types";
import { useAsync, getErrorMessage } from "../../lib/useAsync";
import { useToast } from "../../components/toast";
import { isReadable } from "../../components/Reader";
import { Btn, Empty, ErrorBanner, Spinner } from "../../components/ui";
import { confirmAction } from "../../lib/confirm";
import {
  initialTrack,
  plural,
  selectionForFilter,
  summarizeTrack,
  type TrackFilter,
} from "../../lib/curriculumView";
import { TrackOverview } from "./TrackOverview";
import { ModuleCard, type ModuleHandlers } from "./ModuleCard";

interface MapViewProps {
  onOpenReader: (resource: Resource) => void;
}

/** Every track's tree, loaded together so the overview can show progress. */
async function loadTrees(): Promise<TrackTree[]> {
  const tracks = await api.listTracks();
  return Promise.all(tracks.map((t) => api.getTrackTree(t.id)));
}

/** The reading plan: a track overview on top, the chosen track's modules below. */
export function MapView({ onOpenReader }: MapViewProps) {
  const toast = useToast();
  const trees = useAsync<TrackTree[]>(loadTrees, []);
  const [filter, setFilter] = useState<TrackFilter>("active");
  const [selected, setSelected] = useState<number | null>(null);

  const summaries = useMemo(() => (trees.data ?? []).map(summarizeTrack), [trees.data]);

  // Land on the first active track, or the first of any kind if none is active.
  useEffect(() => {
    if (selected !== null) return;
    const first = initialTrack(summaries);
    if (!first) return;
    setSelected(first.id);
    if (first.state !== "active") setFilter(first.state === "archived" ? "archived" : "all");
  }, [summaries, selected]);

  const tree = trees.data?.find((t) => t.track.id === selected) ?? null;
  const mastery = useAsync<MasteryAssessment[]>(
    () => (selected === null ? Promise.resolve([]) : api.trackMastery(selected)),
    [selected],
  );
  const byModule = useMemo(() => {
    const m = new Map<number, MasteryAssessment>();
    for (const a of mastery.data ?? []) m.set(a.moduleId, a);
    return m;
  }, [mastery.data]);

  const reloadAll = () => {
    void trees.reload();
    void mastery.reload();
  };

  /** Run a change, then refresh; failures surface as a toast. */
  const change = async (work: () => Promise<unknown>, done?: string) => {
    try {
      await work();
      if (done) toast(done);
      reloadAll();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const read = async (unit: UnitNode) => {
    if (unit.unit.resourceId === null) return;
    try {
      const resource = await api.getResource(unit.unit.resourceId);
      if (isReadable(resource.filePath)) onOpenReader(resource);
      else toast("No EPUB or PDF is linked to this book yet. Link one in Settings or Library.", true);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const handlers: ModuleHandlers = {
    onRead: (unit) => void read(unit),
    onSetStatus: (id, status) => void change(() => api.updateUnit(id, { status })),
    onToggleChapter: (id, done) => void change(() => api.setSubunitStatus(id, done ? "done" : "planned")),
    onSetModuleStatus: (id, status) => void change(() => api.updateModule(id, { status })),
    onSetMastery: (id, level) => void change(() => api.updateModule(id, { masteryLevel: level })),
    onApplyComputed: (id) => void change(() => api.applyComputedMastery(id), "Level updated"),
  };

  const toggleArchive = async (t: TrackTree) => {
    const { id, name, archived } = t.track;
    if (
      !archived &&
      !(await confirmAction(
        `Archive "${name}"? It disappears from Today and the rotation; all its data is kept and this is reversible.`,
      ))
    )
      return;
    await change(() => api.archiveTrack(id, !archived));
  };

  if (trees.error) return <ErrorBanner message={trees.error} onRetry={trees.reload} />;
  if (!trees.data) return <Spinner label="Loading the reading plan…" />;
  if (trees.data.length === 0) return <Empty>No tracks yet.</Empty>;

  return (
    <>
      <TrackOverview
        summaries={summaries}
        filter={filter}
        onFilter={(next) => {
          setFilter(next);
          setSelected(selectionForFilter(summaries, next, selected));
        }}
        selected={selected}
        onSelect={setSelected}
      />

      {tree && (
        <>
          <div className="cv-track-head">
            <h2>{tree.track.name}</h2>
            <span className="cv-num">{plural(tree.modules.length, "module")}</span>
            <Btn variant="ghost" onClick={() => void toggleArchive(tree)}>
              {tree.track.archived ? "Unarchive" : "Archive"}
            </Btn>
          </div>
          {tree.track.goal && <p className="cv-track-goal">{tree.track.goal}</p>}
          {tree.modules.length === 0 && <Empty>No modules yet.</Empty>}
          {tree.modules.map((node) => (
            <ModuleCard
              key={node.module.id}
              node={node}
              assessment={byModule.get(node.module.id)}
              {...handlers}
            />
          ))}
        </>
      )}
    </>
  );
}

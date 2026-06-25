import { useEffect, useState } from "react";
import * as api from "../api";
import type { Track, TrackTree } from "../api/types";
import { MASTERY_TIERS } from "../api/types";
import { useAsync } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { getErrorMessage } from "../lib/useAsync";
import { Empty, ErrorBanner, Panel, Pill, Spinner } from "../components/ui";

const STATUSES = ["planned", "active", "consolidating", "done"];

function statusTone(status: string): string | undefined {
  if (status === "active") return "active";
  if (status === "done") return "done";
  if (status === "consolidating") return "consolidating";
  return undefined;
}

export default function Curriculum() {
  const tracks = useAsync(() => api.listTracks(), []);
  const [selected, setSelected] = useState<number | null>(null);

  useEffect(() => {
    if (selected === null && tracks.data && tracks.data.length > 0) {
      setSelected(tracks.data[0].id);
    }
  }, [tracks.data, selected]);

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Curriculum</h1>
          <div className="subtitle">The whole program, expressed as data.</div>
        </div>
      </div>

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
                  onClick={() => setSelected(t.id)}
                >
                  <div className="grow">
                    <div className="title">{t.name}</div>
                    {t.goal && <div className="sub truncate">{t.goal}</div>}
                  </div>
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
  const { data, error, loading, reload, setData } = useAsync<TrackTree>(
    () => api.getTrackTree(trackId),
    [trackId],
  );

  const setModuleStatus = async (id: number, status: string) => {
    try {
      await api.updateModule(id, { status });
      void reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const setMastery = async (id: number, level: number) => {
    try {
      await api.updateModule(id, { masteryLevel: level });
      void reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const cycleUnit = async (id: number, status: string) => {
    const next = status === "planned" ? "active" : status === "active" ? "done" : "planned";
    try {
      await api.updateUnit(id, { status: next });
      // optimistic local update
      if (data) {
        setData({
          ...data,
          modules: data.modules.map((m) => ({
            ...m,
            units: m.units.map((u) => (u.id === id ? { ...u, status: next } : u)),
          })),
        });
      }
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  if (loading) return <Panel><Spinner /></Panel>;
  if (error) return <Panel><ErrorBanner message={error} onRetry={reload} /></Panel>;
  if (!data) return <Panel><Empty>Not found.</Empty></Panel>;

  return (
    <Panel
      title={data.track.name}
      action={<span className="muted">{data.modules.length} modules</span>}
    >
      {data.track.goal && <p className="dim" style={{ marginTop: 0 }}>{data.track.goal}</p>}

      {data.modules.length === 0 && <Empty>No modules yet.</Empty>}

      {data.modules.map((node) => (
        <div className="tree-module" key={node.module.id}>
          <div className="tree-module-head">
            <div className="grow">
              <div style={{ fontWeight: 600 }}>{node.module.name}</div>
              {node.module.outcome && <div className="sub muted">{node.module.outcome}</div>}
            </div>
            <Pill tone={statusTone(node.module.status)}>{node.module.status}</Pill>
            <select
              value={node.module.status}
              onChange={(e) => void setModuleStatus(node.module.id, e.target.value)}
              style={{ width: 140 }}
            >
              {STATUSES.map((s) => (
                <option key={s} value={s}>
                  {s}
                </option>
              ))}
            </select>
          </div>

          <div className="tree-units">
            <div className="row spread" style={{ marginBottom: 8 }}>
              <div
                className="mastery-track"
                title={`Mastery: ${MASTERY_TIERS[node.module.masteryLevel] ?? "Novice"}`}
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
              <span className="muted" style={{ fontSize: 12 }}>
                {MASTERY_TIERS[node.module.masteryLevel] ?? "Novice"}
              </span>
            </div>

            {node.units.map((u) => (
              <div className="tree-unit" key={u.id} onClick={() => void cycleUnit(u.id, u.status)}>
                <span className={`dot ${u.status === "done" ? "done" : u.status === "active" ? "active" : ""}`} />
                <span className="grow truncate">{u.name}</span>
                <span className="muted" style={{ fontSize: 11 }}>
                  {u.status}
                </span>
              </div>
            ))}
            {node.units.length === 0 && <div className="muted" style={{ fontSize: 12 }}>No units.</div>}
          </div>
        </div>
      ))}
    </Panel>
  );
}
